use indoc::formatdoc;
use indoc::indoc;
use std::collections::BTreeMap;
use std::path::PathBuf;

use actionlint_conformance_testing::reference_conformance::AdapterError;
use actionlint_conformance_testing::reference_conformance::AssessmentCategory;
use actionlint_conformance_testing::reference_conformance::AssessmentFinding;
use actionlint_conformance_testing::reference_conformance::AssessmentGroup;
use actionlint_conformance_testing::reference_conformance::CaseIdentifier;
use actionlint_conformance_testing::reference_conformance::CaseObservation;
use actionlint_conformance_testing::reference_conformance::ComparisonCriterion;
use actionlint_conformance_testing::reference_conformance::FixtureLimit;
use actionlint_conformance_testing::reference_conformance::FixtureStructureProblem;
use actionlint_conformance_testing::reference_conformance::InputKind;
use actionlint_conformance_testing::reference_conformance::ObservedProblem;
use actionlint_conformance_testing::reference_conformance::PipelineStage;
use actionlint_conformance_testing::reference_conformance::RecordedDifferences;
use actionlint_conformance_testing::reference_conformance::RecordedDifferencesError;
use actionlint_conformance_testing::reference_conformance::RecordedObservation;
use actionlint_conformance_testing::reference_conformance::ReferenceCase;
use actionlint_conformance_testing::reference_conformance::ReferenceExpectation;
use actionlint_conformance_testing::reference_conformance::ReferenceProject;
use actionlint_conformance_testing::reference_conformance::RustVerdict;
use actionlint_conformance_testing::reference_conformance::StaleRecord;
use actionlint_conformance_testing::reference_conformance::compare_with_records;
use actionlint_conformance_testing::reference_conformance::language_service_test_cases;
use actionlint_conformance_testing::reference_conformance::manifest_load_expectations;
use actionlint_conformance_testing::reference_conformance::observe_rust_verdict;
use actionlint_conformance_testing::reference_conformance::parse_recorded_differences;
use actionlint_conformance_testing::reference_conformance::read_recorded_differences;
use actionlint_conformance_testing::reference_conformance::reader_fixture_case;
use actionlint_conformance_testing::reference_conformance::split_reader_fixture_documents;
use actionlint_conformance_testing::reference_conformance::validate_recorded_differences;
use actionlint_conformance_testing::upstream_checkouts::UnreadablePinnedUpstreamFile;
use actionlint_conformance_testing::upstream_checkouts::read_pinned_upstream_file;

fn case(input: &str, input_kind: InputKind, criterion: ComparisonCriterion) -> ReferenceCase {
    ReferenceCase {
        identifier: CaseIdentifier::new("test/case"),
        input: input.to_owned(),
        input_kind,
        reference_expectation: ReferenceExpectation::Accepted,
        criterion,
    }
}

fn problem(text: &str) -> ObservedProblem {
    ObservedProblem::try_from(text.to_owned()).unwrap()
}

const VALID_WORKFLOW: &str = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};

const WORKFLOW_WITH_UNKNOWN_JOB_KEY: &str = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            stepz: []
            steps:
              - run: echo ok
    "#};

const WORKFLOW_WITH_CONTAINER_COMMAND: &str = indoc! {r#"
    on: push
    jobs:
      build:
        runs-on: ubuntu-latest
        container:
          image: node:20
          command: node
        steps:
          - run: echo hi
"#};

#[test]
fn reader_fixture_documents_split_on_lf_and_crlf_separators() {
    similar_asserts::assert_eq!(
        actual: split_reader_fixture_documents(concat!(
            "a: 1\n",
            "---\n",
            "on: push\r\n",
            "---\r\n",
            "{}\n",
        )),
        expected: ["a: 1", "on: push", "{}\n"]
    );
    similar_asserts::assert_eq!(
        actual: split_reader_fixture_documents(indoc! {r#"
            a: 1
            --- not a separator
            b: 2"#}),
        expected: [indoc! {r#"
            a: 1
            --- not a separator
            b: 2"#}]
    );
}

#[test]
fn a_single_limit_error_makes_the_limit_problem_the_rejection_witness() {
    let fixture = indoc! {r#"
        max-depth: 5
        ---
        on: push
        ---
        {"errors":[{"Message":"x: Maximum object depth exceeded"}]}
    "#};
    let case = reader_fixture_case("limit.yml", fixture).unwrap();
    similar_asserts::assert_eq!(actual: case.input, expected: "on: push");
    similar_asserts::assert_eq!(actual: case.reference_expectation, expected: ReferenceExpectation::Rejected);
    similar_asserts::assert_eq!(
        actual: case.criterion,
        expected: ComparisonCriterion::RejectionByFixtureLimit {
            limit: FixtureLimit::MaximumObjectDepth
        }
    );
}

#[test]
fn reader_fixtures_without_limits_compare_acceptance() {
    let accepted = reader_fixture_case(
        "accepted.yml",
        indoc! {r#"
            skip:
              - TypeScript
            ---
            on: push
            ---
            {"jobs": []}
        "#},
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: accepted.reference_expectation,
        expected: ReferenceExpectation::Accepted
    );
    similar_asserts::assert_eq!(actual: accepted.criterion, expected: ComparisonCriterion::Acceptance);
    let rejected = reader_fixture_case(
        "rejected.yml",
        indoc! {r#"
            include-source: false
            ---
            on: push
            ---
            {"errors":[{"Message":"a"},{"Message":"b"}]}
        "#},
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: rejected.reference_expectation,
        expected: ReferenceExpectation::Rejected
    );
    similar_asserts::assert_eq!(actual: rejected.criterion, expected: ComparisonCriterion::Acceptance);
    let limit_with_two_errors = reader_fixture_case(
        "two.yml",
        indoc! {r#"
            max-file-size: 1
            ---
            on: push
            ---
            {"errors":[{"Message":"a"},{"Message":"b"}]}
        "#},
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: limit_with_two_errors.criterion,
        expected: ComparisonCriterion::Acceptance
    );
}

#[test]
fn reader_fixtures_with_an_unexpected_structure_are_errors() {
    let structure_problem = |fixture: &str| match reader_fixture_case("bad.yml", fixture) {
        Err(AdapterError::FixtureStructureChanged { problem, .. }) => problem,
        other => panic!("{other:?}"),
    };
    similar_asserts::assert_eq!(
        actual: structure_problem(indoc! {r#"
            on: push
            ---
            {}"#}),
        expected: FixtureStructureProblem::FewerThanThreeDocuments { document_count: 2 }
    );
    similar_asserts::assert_eq!(
        actual: structure_problem(indoc! {r#"
                max-depth: 1
                max-file-size: 2
                ---
                on: push
                ---
                {"errors":[{"Message":"a"}]}"#}),
        expected: FixtureStructureProblem::MoreThanOneLimitInMetadata
    );
    similar_asserts::assert_eq!(
        actual: structure_problem(indoc! {r#"
            a: 1
            ---
            on: push
            ---
            not json"#}),
        expected: FixtureStructureProblem::MalformedExpectedErrors
    );
    similar_asserts::assert_eq!(
        actual: structure_problem(indoc! {r#"
            - [
            ---
            on: push
            ---
            {}"#}),
        expected: FixtureStructureProblem::UnreadableMetadata
    );
}

const LANGUAGE_SERVICE_TESTS: &str = r#"describe("cases", () => {
  it("allows command", async () => {
    const input = `
on: push
`;
    const result = await validate(createDocument("wf.yaml", input));
    const commandErrors = result.filter(d => d.message.includes("command"));
    expect(commandErrors).toEqual([]);
  });

  it("rejects things", async () => {
    const doc = createDocument("wf.yaml", `
on: pull
`);
    const result = await validate(doc);
    expect(result).toBeDefined();
    expect(result.length).toBeGreaterThan(0);
  });

  it("completes", async () => {
    const doc = createDocument("wf.yaml", `
on: cycle
`);
    const result = await validate(doc);
    expect(result).toBeDefined();
  });
});
"#;

#[test]
fn language_service_blocks_become_cases_with_their_assertions() {
    let cases = language_service_test_cases("file.test.ts", LANGUAGE_SERVICE_TESTS, 3).unwrap();
    let summary: Vec<(&str, &str, ReferenceExpectation, &ComparisonCriterion)> = cases
        .iter()
        .map(|case| {
            (
                case.identifier.as_str(),
                case.input.as_str(),
                case.reference_expectation,
                &case.criterion,
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: summary,
        expected: [
            (
                "file.test.ts/allows command",
                indoc! {r#"

                    on: push
                "#},
                ReferenceExpectation::Accepted,
                &ComparisonCriterion::ProblemsWhoseSourceTextContains {
                    words: vec!["command".to_owned()]
                }
            ),
            (
                "file.test.ts/rejects things",
                indoc! {r#"

                    on: pull
                "#},
                ReferenceExpectation::Rejected,
                &ComparisonCriterion::Acceptance
            ),
            (
                "file.test.ts/completes",
                indoc! {r#"

                    on: cycle
                "#},
                ReferenceExpectation::Accepted,
                &ComparisonCriterion::CompletionWithoutPanic
            ),
        ]
    );
}

#[test]
fn language_service_files_with_another_structure_are_errors() {
    let structure_problem =
        |text: &str, count: usize| match language_service_test_cases("f.ts", text, count) {
            Err(AdapterError::FixtureStructureChanged { problem, .. }) => problem,
            other => panic!("{other:?}"),
        };
    similar_asserts::assert_eq!(
        actual: structure_problem(LANGUAGE_SERVICE_TESTS, 2),
        expected: FixtureStructureProblem::UnexpectedTestBlockCount {
            expected: 2,
            found: 3
        }
    );
    similar_asserts::assert_eq!(
        actual: structure_problem(
            concat!(
                "  it(\"x\", async () => {\n",
                " const a = `on: ${b}`;\n",
                " expect(r).toEqual([]);\n",
            ),
            1
        ),
        expected: FixtureStructureProblem::NotExactlyOneLiteralTemplate
    );
    similar_asserts::assert_eq!(
        actual: structure_problem(
            concat!(
                "  it(\"x\", async () => {\n",
                " const a = `on: push`;\n",
                " expect(r).toBe(1);\n",
            ),
            1
        ),
        expected: FixtureStructureProblem::UnrecognizedAssertion
    );
}

const MANIFEST_MANAGER_TESTS: &str = r#"
        public void Load_Accepted()
        {
            var result = actionManifest.Load(_ec.Object, Path.Combine(TestUtil.GetTestDataPath(), "accepted_action.yml"));
        }
        public void Load_Rejected()
        {
            var path = Path.Combine(TestUtil.GetTestDataPath(), "rejected_action.yml");
            Assert.Throws<ArgumentException>(() => actionManifest.Load(_ec.Object, path));
        }
        public void Load_WithoutFixture()
        {
            Assert.Throws<ArgumentException>(() => actionManifest.Load(_ec.Object, "inline"));
        }
        public void Load_AcceptedAgain()
        {
            var result = actionManifest.Load(_ec.Object, Path.Combine(TestUtil.GetTestDataPath(), "accepted_action.yml"));
        }
        public void Evaluate_Other()
        {
            var result = actionManifest.Load(_ec.Object, Path.Combine(TestUtil.GetTestDataPath(), "evaluated_action.yml"));
        }
"#;

#[test]
fn manifest_load_tests_give_one_expectation_per_fixture() {
    let expectations = manifest_load_expectations(MANIFEST_MANAGER_TESTS).unwrap();
    similar_asserts::assert_eq!(
        actual: expectations,
        expected: BTreeMap::from([
            (
                "accepted_action.yml".to_owned(),
                ReferenceExpectation::Accepted
            ),
            (
                "rejected_action.yml".to_owned(),
                ReferenceExpectation::Rejected
            ),
        ])
    );
}

#[test]
fn contradictory_manifest_load_tests_are_an_error() {
    let contradictory = formatdoc!(
        r#"
            {MANIFEST_MANAGER_TESTS}
                    public void Load_Contradiction()
                    {{
                        Assert.Throws<ArgumentException>(() => actionManifest.Load(_ec.Object, Path.Combine(TestUtil.GetTestDataPath(), "accepted_action.yml")));
                    }}
        "#
    );
    similar_asserts::assert_eq!(
        actual: manifest_load_expectations(&contradictory),
        expected: Err(AdapterError::FixtureStructureChanged {
            fixture: "src/Test/L0/Worker/ActionManifestManagerL0.cs/accepted_action.yml".to_owned(),
            problem: FixtureStructureProblem::ContradictoryExpectations,
        })
    );
    similar_asserts::assert_eq!(
        actual: manifest_load_expectations("public void Evaluate_Only() {}"),
        expected: Err(AdapterError::NoFixtureFiles {
            directory: PathBuf::from("src/Test/TestData")
        })
    );
}

#[test]
fn a_valid_workflow_is_accepted_and_an_unknown_job_key_is_rejected() {
    let accepted = case(
        VALID_WORKFLOW,
        InputKind::Workflow,
        ComparisonCriterion::Acceptance,
    );
    similar_asserts::assert_eq!(
        actual: observe_rust_verdict(&accepted).unwrap(),
        expected: RustVerdict::Accepted
    );
    let rejected = case(
        WORKFLOW_WITH_UNKNOWN_JOB_KEY,
        InputKind::Workflow,
        ComparisonCriterion::Acceptance,
    );
    similar_asserts::assert_eq!(
        actual: observe_rust_verdict(&rejected).unwrap(),
        expected: RustVerdict::Rejected(vec![problem("builtin-rule/syntax-check/unknown-key")])
    );
}

#[test]
fn a_source_text_filter_counts_only_problems_that_contain_its_words() {
    let filtered = |word: &str| {
        observe_rust_verdict(&case(
            WORKFLOW_WITH_CONTAINER_COMMAND,
            InputKind::Workflow,
            ComparisonCriterion::ProblemsWhoseSourceTextContains {
                words: vec![word.to_owned()],
            },
        ))
        .unwrap()
    };
    similar_asserts::assert_eq!(
        actual: filtered("command"),
        expected: RustVerdict::Rejected(vec![problem("builtin-rule/syntax-check/unknown-key")])
    );
    similar_asserts::assert_eq!(actual: filtered("entrypoint"), expected: RustVerdict::Accepted);
}

#[test]
fn a_limit_criterion_counts_only_problems_that_witness_the_limit() {
    let verdict = observe_rust_verdict(&case(
        WORKFLOW_WITH_UNKNOWN_JOB_KEY,
        InputKind::Workflow,
        ComparisonCriterion::RejectionByFixtureLimit {
            limit: FixtureLimit::MaximumObjectDepth,
        },
    ))
    .unwrap();
    similar_asserts::assert_eq!(actual: verdict, expected: RustVerdict::Accepted);
}

#[test]
fn a_nesting_depth_problem_witnesses_the_object_depth_limit() {
    let deeply_nested = formatdoc!(
        r#"
        on: push
        env: {}1{}
    "#,
        "[".repeat(300),
        "]".repeat(300)
    );
    similar_asserts::assert_eq!(
        actual: observe_rust_verdict(&case(
            &deeply_nested,
            InputKind::Workflow,
            ComparisonCriterion::RejectionByFixtureLimit {
                limit: FixtureLimit::MaximumObjectDepth,
            },
        )),
        expected: Ok(RustVerdict::Rejected(vec![problem(
            "builtin-rule/syntax-check/template-limit-exceeded"
        )]))
    );
}

#[test]
fn a_yaml_stream_is_judged_by_yaml_syntax_alone() {
    let unknown_keys = case(
        "whatever: 1\n",
        InputKind::YamlStream,
        ComparisonCriterion::Acceptance,
    );
    similar_asserts::assert_eq!(
        actual: observe_rust_verdict(&unknown_keys).unwrap(),
        expected: RustVerdict::Accepted
    );
    let unused_anchor = case(
        "a: &anchor 1\n",
        InputKind::YamlStream,
        ComparisonCriterion::Acceptance,
    );
    similar_asserts::assert_eq!(
        actual: observe_rust_verdict(&unused_anchor).unwrap(),
        expected: RustVerdict::Accepted
    );
    let tab_indented = case(
        concat!("a:\n", "\t- b\n",),
        InputKind::YamlStream,
        ComparisonCriterion::Acceptance,
    );
    similar_asserts::assert_eq!(
        actual: observe_rust_verdict(&tab_indented),
        expected: Ok(RustVerdict::Rejected(vec![problem("yaml-syntax/tab-in-indentation")]))
    );
}

#[test]
fn action_manifests_ignore_unknown_root_keys_and_reject_unknown_runtimes() {
    let ignored_key = case(
        indoc! {r#"
            name: a
            description: b
            author-email: c
            runs:
              using: node24
              main: index.js
        "#},
        InputKind::ActionManifest,
        ComparisonCriterion::Acceptance,
    );
    similar_asserts::assert_eq!(
        actual: observe_rust_verdict(&ignored_key).unwrap(),
        expected: RustVerdict::Accepted
    );
    let unknown_runtime = case(
        indoc! {r#"
            name: a
            description: b
            runs:
              using: nonexistent
              main: index.js
        "#},
        InputKind::ActionManifest,
        ComparisonCriterion::Acceptance,
    );
    similar_asserts::assert_eq!(
        actual: observe_rust_verdict(&unknown_runtime),
        expected: Ok(RustVerdict::Rejected(vec![problem(
            "builtin-rule/syntax-check/disallowed-value"
        )]))
    );
}

#[test]
fn completion_criteria_differ_only_when_the_pipeline_panics() {
    let completion = case(
        VALID_WORKFLOW,
        InputKind::Workflow,
        ComparisonCriterion::CompletionWithoutPanic,
    );
    let rejected = RustVerdict::Rejected(vec![problem("builtin-rule/syntax-check/unknown-key")]);
    assert!(!rejected.differs_from_reference(&completion));
    assert!(RustVerdict::Panicked.differs_from_reference(&completion));
    let acceptance = case(
        VALID_WORKFLOW,
        InputKind::Workflow,
        ComparisonCriterion::Acceptance,
    );
    assert!(rejected.differs_from_reference(&acceptance));
    assert!(!RustVerdict::Accepted.differs_from_reference(&acceptance));
}

#[test]
fn observed_problems_round_trip_through_their_text_form() {
    let observed = problem("builtin-rule/syntax-check/invalid-template");
    similar_asserts::assert_eq!(
        actual: observed.clone(),
        expected: ObservedProblem {
            stage: PipelineStage::BuiltinRule,
            kind: "syntax-check/invalid-template".to_owned(),
        }
    );
    similar_asserts::assert_eq!(
        actual: String::from(observed),
        expected: "builtin-rule/syntax-check/invalid-template"
    );
    let parsed = |text: &str| {
        (
            text.to_owned(),
            ObservedProblem::try_from(text.to_owned()).map_err(|error| error.to_string()),
        )
    };
    similar_asserts::assert_eq!(
        actual: [parsed("lowering"), parsed("lowering/"), parsed("parsing/unknown-key")],
        expected: [
            ("lowering".to_owned(), Err(format!("{:?}", "lowering"))),
            ("lowering/".to_owned(), Err(format!("{:?}", "lowering/"))),
            (
                "parsing/unknown-key".to_owned(),
                Err(format!("{:?}", "parsing/unknown-key"))
            ),
        ]
    );
}

fn observation(expectation: ReferenceExpectation, verdict: RustVerdict) -> RecordedObservation {
    RecordedObservation {
        reference_expectation: expectation,
        rust_verdict: verdict,
    }
}

fn group(category: AssessmentCategory, cases: &[(&str, RecordedObservation)]) -> AssessmentGroup {
    AssessmentGroup {
        findings: vec![AssessmentFinding {
            category,
            rationale: "reason".to_owned(),
            sources: vec!["fixture:x".to_owned()],
        }],
        cases: cases
            .iter()
            .map(|(identifier, observation)| {
                (CaseIdentifier::new(*identifier), observation.clone())
            })
            .collect(),
    }
}

fn observed(identifier: &str, observation: RecordedObservation, differs: bool) -> CaseObservation {
    CaseObservation {
        reference: ReferenceProject::YamlTestSuite,
        identifier: CaseIdentifier::new(identifier),
        observation,
        differs_from_reference: differs,
    }
}

#[test]
fn comparison_separates_current_stale_resolved_and_unrecorded_cases() {
    let rejected_by_rust = observation(
        ReferenceExpectation::Accepted,
        RustVerdict::Rejected(vec![problem("builtin-rule/syntax-check/unknown-key")]),
    );
    let accepted_by_rust = observation(ReferenceExpectation::Rejected, RustVerdict::Accepted);
    let agreement = observation(ReferenceExpectation::Accepted, RustVerdict::Accepted);
    let observations = [
        observed("current", rejected_by_rust.clone(), true),
        observed("stale", accepted_by_rust.clone(), true),
        observed("resolved", agreement.clone(), false),
        observed("unrecorded", accepted_by_rust.clone(), true),
        observed("agreement", agreement.clone(), false),
        observed("agreement", agreement.clone(), false),
    ];
    let recorded = RecordedDifferences {
        assessment_groups: vec![
            group(
                AssessmentCategory::ActionlintGap,
                &[
                    ("current", rejected_by_rust.clone()),
                    ("stale", rejected_by_rust.clone()),
                ],
            ),
            group(
                AssessmentCategory::ReferenceGap,
                &[
                    ("resolved", accepted_by_rust.clone()),
                    ("missing", accepted_by_rust.clone()),
                ],
            ),
        ],
    };
    let report = compare_with_records(&observations, &recorded);
    let tally = report.tallies[&ReferenceProject::YamlTestSuite];
    similar_asserts::assert_eq!(
        actual: (tally.cases, tally.agreements, tally.differences),
        expected: (6, 3, 3)
    );
    similar_asserts::assert_eq!(
        actual: report
            .unrecorded_differences
            .keys()
            .map(CaseIdentifier::as_str)
            .collect::<Vec<_>>(),
        expected: ["unrecorded"]
    );
    similar_asserts::assert_eq!(
        actual: report.stale_records,
        expected: vec![StaleRecord {
            case: CaseIdentifier::new("stale"),
            recorded: rejected_by_rust.clone(),
            observed: accepted_by_rust.clone(),
        }]
    );
    similar_asserts::assert_eq!(actual: report.resolved_records, expected: [CaseIdentifier::new("resolved")]);
    similar_asserts::assert_eq!(
        actual: report.records_without_case,
        expected: [CaseIdentifier::new("missing")]
    );
    similar_asserts::assert_eq!(actual: report.duplicate_cases, expected: [CaseIdentifier::new("agreement")]);
    similar_asserts::assert_eq!(
        actual: report.current_cases_by_category,
        expected: BTreeMap::from([(
            (
                ReferenceProject::YamlTestSuite,
                AssessmentCategory::ActionlintGap
            ),
            1
        )])
    );
}

#[test]
fn recorded_differences_parse_from_json() {
    similar_asserts::assert_eq!(
        actual: parse_recorded_differences(
            r#"{"assessment_groups":[{"findings":[{"category":"unassessed","rationale":"Open question: which?"}],"cases":{"a/b":{"reference_expectation":"rejected","rust_verdict":{"rejected":["yaml-syntax/bad-indentation"]}}}}]}"#,
        ),
        expected: Ok(RecordedDifferences {
            assessment_groups: vec![AssessmentGroup {
                findings: vec![AssessmentFinding {
                    category: AssessmentCategory::Unassessed,
                    rationale: "Open question: which?".to_owned(),
                    sources: Vec::new(),
                }],
                cases: BTreeMap::from([(
                    CaseIdentifier::new("a/b"),
                    observation(
                        ReferenceExpectation::Rejected,
                        RustVerdict::Rejected(vec![problem("yaml-syntax/bad-indentation")])
                    )
                )]),
            }],
        })
    );
    let malformed = [
        r#"{"assessment_groups":[],"extra":1}"#,
        r#"{"assessment_groups":[{"findings":[{"category":"correct","rationale":"r"}],"cases":{}}]}"#,
        r#"{"assessment_groups":[{"findings":[],"cases":{"a":{"reference_expectation":"rejected","rust_verdict":{"rejected":["parsing/x"]}}}}]}"#,
    ];
    similar_asserts::assert_eq!(
        actual: malformed
            .map(|text| (text, parse_recorded_differences(text))),
        expected: [
            (malformed[0], Err(RecordedDifferencesError::MalformedJson { line: 1, column: 31 })),
            (malformed[1], Err(RecordedDifferencesError::MalformedJson { line: 1, column: 56 })),
            (malformed[2], Err(RecordedDifferencesError::MalformedJson { line: 1, column: 126 })),
        ]
    );
}

#[test]
fn invalid_assessments_are_rejected() {
    let valid = || RecordedDifferences {
        assessment_groups: vec![group(
            AssessmentCategory::ExtraLint,
            &[(
                "case",
                observation(ReferenceExpectation::Rejected, RustVerdict::Accepted),
            )],
        )],
    };
    similar_asserts::assert_eq!(actual: validate_recorded_differences(&valid()), expected: Ok(()));
    let mut without_cases = valid();
    without_cases.assessment_groups[0].cases.clear();
    let mut without_findings = valid();
    without_findings.assessment_groups[0].findings.clear();
    let mut blank_rationale = valid();
    blank_rationale.assessment_groups[0].findings[0].rationale = " ".to_owned();
    let mut without_sources = valid();
    without_sources.assessment_groups[0].findings[0]
        .sources
        .clear();
    let mut blank_source = valid();
    blank_source.assessment_groups[0].findings[0].sources = vec![" ".to_owned()];
    let mut duplicate_case = valid();
    duplicate_case
        .assessment_groups
        .push(duplicate_case.assessment_groups[0].clone());
    let expected_errors = [
        (
            without_cases,
            RecordedDifferencesError::GroupWithoutCases { group_index: 0 },
        ),
        (
            without_findings,
            RecordedDifferencesError::GroupWithoutFindings { group_index: 0 },
        ),
        (
            blank_rationale,
            RecordedDifferencesError::BlankRationale { group_index: 0 },
        ),
        (
            without_sources,
            RecordedDifferencesError::AssessmentWithoutSources {
                group_index: 0,
                category: AssessmentCategory::ExtraLint,
            },
        ),
        (
            blank_source,
            RecordedDifferencesError::BlankSource { group_index: 0 },
        ),
        (
            duplicate_case,
            RecordedDifferencesError::CaseInMoreThanOneGroup {
                case: CaseIdentifier::new("case"),
            },
        ),
    ];
    for (recorded, expected) in expected_errors {
        similar_asserts::assert_eq!(actual: validate_recorded_differences(&recorded), expected: Err(expected));
    }
    let mut unassessed_without_sources = valid();
    unassessed_without_sources.assessment_groups[0].findings[0].category =
        AssessmentCategory::Unassessed;
    unassessed_without_sources.assessment_groups[0].findings[0]
        .sources
        .clear();
    similar_asserts::assert_eq!(
        actual: validate_recorded_differences(&unassessed_without_sources),
        expected: Ok(())
    );
}

#[test]
fn a_missing_or_empty_checkout_is_an_error() {
    let missing =
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("missing-reference-checkout");
    let empty = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("empty-reference-checkout");
    std::fs::create_dir_all(&empty).unwrap();
    similar_asserts::assert_eq!(
        actual: ReferenceProject::ALL
            .map(|reference| (reference, reference.load_cases_from(&missing))),
        expected: ReferenceProject::ALL.map(|reference| {
            (
                reference,
                Err(AdapterError::MissingCheckout {
                    path: missing.clone(),
                }),
            )
        })
    );
    let unreadable = |path: PathBuf| {
        Err(AdapterError::UnreadablePath {
            path,
            error_kind: std::io::ErrorKind::NotFound,
        })
    };
    similar_asserts::assert_eq!(
        actual: ReferenceProject::ALL.map(|reference| (reference, reference.load_cases_from(&empty))),
        expected: [
            (
                ReferenceProject::ActionsLanguageServices,
                unreadable(empty.join("workflow-parser/testdata/reader")),
            ),
            (
                ReferenceProject::ActionsRunner,
                unreadable(empty.join("src/Test/L0/Worker/ActionManifestManagerL0.cs")),
            ),
            (
                ReferenceProject::YamlTestSuite,
                Err(AdapterError::NoFixtureFiles {
                    directory: empty.clone()
                }),
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: read_recorded_differences(&missing),
        expected: Err(RecordedDifferencesError::UnreadableFile {
            path: missing.clone(),
            error_kind: std::io::ErrorKind::NotFound,
        })
    );
}

#[test]
fn reading_an_absent_pinned_upstream_file_names_the_path_and_the_bootstrap_command() {
    let absent =
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("absent-upstream/catalogue.json");
    let unreadable = read_pinned_upstream_file(&absent);
    similar_asserts::assert_eq!(
        actual: unreadable.clone(),
        expected: Err(UnreadablePinnedUpstreamFile {
            path: absent.clone(),
            error_kind: std::io::ErrorKind::NotFound,
        })
    );
    similar_asserts::assert_eq!(
        actual: unreadable.map_err(|error| error.to_string()),
        expected: Err(format!(
            "{} is unreadable (entity not found). Run `mise bootstrap --only tools,repos` to create the pinned checkouts",
            absent.display()
        ))
    );
}

#[test]
fn a_workflow_or_action_manifest_without_a_yaml_document_is_rejected_and_a_yaml_stream_is_not() {
    let verdict = |input: &str, input_kind: InputKind| {
        (
            input.to_owned(),
            input_kind,
            observe_rust_verdict(&case(input, input_kind, ComparisonCriterion::Acceptance)),
        )
    };
    let rejected = |code: &str| Ok(RustVerdict::Rejected(vec![problem(code)]));
    let workflow = "builtin-rule/syntax-check/no-yaml-document";
    let manifest = "builtin-rule/syntax-check/no-yaml-document";
    let comment = "# only a comment\n";
    similar_asserts::assert_eq!(
        actual: [
            verdict("", InputKind::Workflow),
            verdict(comment, InputKind::Workflow),
            verdict("", InputKind::ActionManifest),
            verdict(comment, InputKind::ActionManifest),
            verdict("", InputKind::YamlStream),
        ],
        expected: [
            ("".to_owned(), InputKind::Workflow, rejected(workflow)),
            (comment.to_owned(), InputKind::Workflow, rejected(workflow)),
            ("".to_owned(), InputKind::ActionManifest, rejected(manifest)),
            (comment.to_owned(), InputKind::ActionManifest, rejected(manifest)),
            ("".to_owned(), InputKind::YamlStream, Ok(RustVerdict::Accepted)),
        ],
    );
}

#[test]
fn a_colon_inside_a_flow_plain_scalar_rejects_only_action_manifests() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: docker/build-push-action@v6
                with: { tags: actionlint:test }
    "#};
    let manifest = indoc! {r#"
        name: n
        description: d
        runs: { using: node20, main: dist:index.js }
    "#};
    let verdict = |input: &str, input_kind: InputKind| {
        observe_rust_verdict(&case(input, input_kind, ComparisonCriterion::Acceptance)).unwrap()
    };
    similar_asserts::assert_eq!(
        actual: verdict(workflow, InputKind::Workflow),
        expected: RustVerdict::Accepted
    );
    similar_asserts::assert_eq!(
        actual: verdict("[a:b]", InputKind::YamlStream),
        expected: RustVerdict::Accepted
    );
    similar_asserts::assert_eq!(
        actual: verdict(manifest, InputKind::ActionManifest),
        expected: RustVerdict::Rejected(vec![problem("builtin-rule/syntax-check/colon-inside-flow-plain-scalar")])
    );
}

#[test]
fn input_fingerprints_are_fnv_1a_64_of_the_utf_8_bytes() {
    use actionlint_conformance_testing::reference_conformance::InputFingerprint;
    similar_asserts::assert_eq!(
        actual: InputFingerprint::of_input("").to_string(),
        expected: "fnv1a64:cbf29ce484222325",
    );
    similar_asserts::assert_eq!(
        actual: InputFingerprint::of_input("a").to_string(),
        expected: "fnv1a64:af63dc4c8601ec8c",
    );
}
