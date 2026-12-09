use indoc::{formatdoc, indoc};
use std::collections::BTreeMap;

use actionlint_conformance_testing::reference_conformance::{
    AdapterError, AssessmentCategory, AssessmentFinding, AssessmentGroup, CaseIdentifier,
    CaseObservation, ComparisonContract, FixtureLimit, FixtureStructureProblem, InputKind,
    ObservedProblem, PipelineStage, RecordedDifferences, RecordedDifferencesError,
    RecordedObservation, ReferenceCase, ReferenceExpectation, ReferenceProject, RustVerdict,
    compare_with_records, language_service_test_cases, manifest_load_expectations,
    observe_rust_verdict, parse_recorded_differences, read_recorded_differences,
    reader_fixture_case, split_reader_fixture_documents, validate_recorded_differences,
};

fn case(input: &str, input_kind: InputKind, contract: ComparisonContract) -> ReferenceCase {
    ReferenceCase {
        identifier: CaseIdentifier::new("test/case"),
        input: input.to_owned(),
        input_kind,
        reference_expectation: ReferenceExpectation::Accepted,
        contract,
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
    assert_eq!(
        split_reader_fixture_documents(concat!(
            "a: 1\n",
            "---\n",
            "on: push\r\n",
            "---\r\n",
            "{}\n",
        )),
        ["a: 1", "on: push", "{}\n"]
    );
    assert_eq!(
        split_reader_fixture_documents(indoc! {r#"
            a: 1
            --- not a separator
            b: 2"#}),
        [indoc! {r#"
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
    assert_eq!(case.input, "on: push");
    assert_eq!(case.reference_expectation, ReferenceExpectation::Rejected);
    assert_eq!(
        case.contract,
        ComparisonContract::RejectionByFixtureLimit {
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
    assert_eq!(
        accepted.reference_expectation,
        ReferenceExpectation::Accepted
    );
    assert_eq!(accepted.contract, ComparisonContract::Acceptance);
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
    assert_eq!(
        rejected.reference_expectation,
        ReferenceExpectation::Rejected
    );
    assert_eq!(rejected.contract, ComparisonContract::Acceptance);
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
    assert_eq!(
        limit_with_two_errors.contract,
        ComparisonContract::Acceptance
    );
}

#[test]
fn reader_fixtures_with_an_unexpected_structure_are_errors() {
    let structure_problem = |fixture: &str| match reader_fixture_case("bad.yml", fixture) {
        Err(AdapterError::FixtureStructureChanged { problem, .. }) => problem,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        structure_problem(indoc! {r#"
            on: push
            ---
            {}"#}),
        FixtureStructureProblem::FewerThanThreeDocuments { document_count: 2 }
    );
    assert_eq!(
        structure_problem(indoc! {r#"
                max-depth: 1
                max-file-size: 2
                ---
                on: push
                ---
                {"errors":[{"Message":"a"}]}"#}),
        FixtureStructureProblem::MoreThanOneLimitInMetadata
    );
    assert_eq!(
        structure_problem(indoc! {r#"
            a: 1
            ---
            on: push
            ---
            not json"#}),
        FixtureStructureProblem::MalformedExpectedErrors
    );
    assert_eq!(
        structure_problem(indoc! {r#"
            - [
            ---
            on: push
            ---
            {}"#}),
        FixtureStructureProblem::UnreadableMetadata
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
    let summary: Vec<(&str, &str, ReferenceExpectation, &ComparisonContract)> = cases
        .iter()
        .map(|case| {
            (
                case.identifier.as_str(),
                case.input.as_str(),
                case.reference_expectation,
                &case.contract,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "file.test.ts/allows command",
                indoc! {r#"

                    on: push
                "#},
                ReferenceExpectation::Accepted,
                &ComparisonContract::ProblemsWhoseSourceTextContains {
                    words: vec!["command".to_owned()]
                }
            ),
            (
                "file.test.ts/rejects things",
                indoc! {r#"

                    on: pull
                "#},
                ReferenceExpectation::Rejected,
                &ComparisonContract::Acceptance
            ),
            (
                "file.test.ts/completes",
                indoc! {r#"

                    on: cycle
                "#},
                ReferenceExpectation::Accepted,
                &ComparisonContract::CompletionWithoutPanic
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
    assert_eq!(
        structure_problem(LANGUAGE_SERVICE_TESTS, 2),
        FixtureStructureProblem::UnexpectedTestBlockCount {
            expected: 2,
            found: 3
        }
    );
    assert_eq!(
        structure_problem(
            concat!(
                "  it(\"x\", async () => {\n",
                " const a = `on: ${b}`;\n",
                " expect(r).toEqual([]);\n",
            ),
            1
        ),
        FixtureStructureProblem::NotExactlyOneLiteralTemplate
    );
    assert_eq!(
        structure_problem(
            concat!(
                "  it(\"x\", async () => {\n",
                " const a = `on: push`;\n",
                " expect(r).toBe(1);\n",
            ),
            1
        ),
        FixtureStructureProblem::UnrecognizedAssertion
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
    assert_eq!(
        expectations,
        BTreeMap::from([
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
    assert!(matches!(
        manifest_load_expectations(&contradictory),
        Err(AdapterError::FixtureStructureChanged {
            problem: FixtureStructureProblem::ContradictoryExpectations,
            ..
        })
    ));
    assert!(matches!(
        manifest_load_expectations("public void Evaluate_Only() {}"),
        Err(AdapterError::NoFixtureFiles { .. })
    ));
}

#[test]
fn a_valid_workflow_is_accepted_and_an_unknown_job_key_is_rejected() {
    let accepted = case(
        VALID_WORKFLOW,
        InputKind::Workflow,
        ComparisonContract::Acceptance,
    );
    assert_eq!(
        observe_rust_verdict(&accepted).unwrap(),
        RustVerdict::Accepted
    );
    let rejected = case(
        WORKFLOW_WITH_UNKNOWN_JOB_KEY,
        InputKind::Workflow,
        ComparisonContract::Acceptance,
    );
    assert_eq!(
        observe_rust_verdict(&rejected).unwrap(),
        RustVerdict::Rejected(vec![problem("lowering/unknown-key")])
    );
}

#[test]
fn a_source_text_filter_counts_only_problems_that_contain_its_words() {
    let filtered = |word: &str| {
        observe_rust_verdict(&case(
            WORKFLOW_WITH_CONTAINER_COMMAND,
            InputKind::Workflow,
            ComparisonContract::ProblemsWhoseSourceTextContains {
                words: vec![word.to_owned()],
            },
        ))
        .unwrap()
    };
    assert_eq!(
        filtered("command"),
        RustVerdict::Rejected(vec![problem("lowering/unknown-key")])
    );
    assert_eq!(filtered("entrypoint"), RustVerdict::Accepted);
}

#[test]
fn a_limit_contract_counts_only_problems_that_witness_the_limit() {
    let verdict = observe_rust_verdict(&case(
        WORKFLOW_WITH_UNKNOWN_JOB_KEY,
        InputKind::Workflow,
        ComparisonContract::RejectionByFixtureLimit {
            limit: FixtureLimit::MaximumObjectDepth,
        },
    ))
    .unwrap();
    assert_eq!(verdict, RustVerdict::Accepted);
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
    let verdict = observe_rust_verdict(&case(
        &deeply_nested,
        InputKind::Workflow,
        ComparisonContract::RejectionByFixtureLimit {
            limit: FixtureLimit::MaximumObjectDepth,
        },
    ))
    .unwrap();
    let RustVerdict::Rejected(problems) = verdict else {
        panic!("{verdict:?}");
    };
    assert!(
        problems
            .iter()
            .all(|problem| problem.kind.ends_with("depth-limit-exceeded")),
        "{problems:?}"
    );
}

#[test]
fn a_yaml_stream_is_judged_by_yaml_syntax_alone() {
    let unknown_keys = case(
        "whatever: 1\n",
        InputKind::YamlStream,
        ComparisonContract::Acceptance,
    );
    assert_eq!(
        observe_rust_verdict(&unknown_keys).unwrap(),
        RustVerdict::Accepted
    );
    let unused_anchor = case(
        "a: &anchor 1\n",
        InputKind::YamlStream,
        ComparisonContract::Acceptance,
    );
    assert_eq!(
        observe_rust_verdict(&unused_anchor).unwrap(),
        RustVerdict::Accepted
    );
    let tab_indented = case(
        concat!("a:\n", "\t- b\n",),
        InputKind::YamlStream,
        ComparisonContract::Acceptance,
    );
    let RustVerdict::Rejected(problems) = observe_rust_verdict(&tab_indented).unwrap() else {
        panic!("tab indentation was accepted");
    };
    assert!(
        problems
            .iter()
            .all(|problem| problem.stage == PipelineStage::YamlSyntax)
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
        ComparisonContract::Acceptance,
    );
    assert_eq!(
        observe_rust_verdict(&ignored_key).unwrap(),
        RustVerdict::Accepted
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
        ComparisonContract::Acceptance,
    );
    let RustVerdict::Rejected(problems) = observe_rust_verdict(&unknown_runtime).unwrap() else {
        panic!("an unknown runtime was accepted");
    };
    assert!(
        problems
            .iter()
            .any(|problem| problem.stage == PipelineStage::Lowering)
    );
}

#[test]
fn completion_contracts_differ_only_when_the_pipeline_panics() {
    let completion = case(
        VALID_WORKFLOW,
        InputKind::Workflow,
        ComparisonContract::CompletionWithoutPanic,
    );
    let rejected = RustVerdict::Rejected(vec![problem("lowering/unknown-key")]);
    assert!(!rejected.differs_from_reference(&completion));
    assert!(RustVerdict::Panicked.differs_from_reference(&completion));
    let acceptance = case(
        VALID_WORKFLOW,
        InputKind::Workflow,
        ComparisonContract::Acceptance,
    );
    assert!(rejected.differs_from_reference(&acceptance));
    assert!(!RustVerdict::Accepted.differs_from_reference(&acceptance));
}

#[test]
fn observed_problems_round_trip_through_their_text_form() {
    let observed = problem("template-reading/recursive-alias");
    assert_eq!(observed.stage, PipelineStage::TemplateReading);
    assert_eq!(observed.kind, "recursive-alias");
    assert_eq!(String::from(observed), "template-reading/recursive-alias");
    for malformed in ["lowering", "lowering/", "parsing/unknown-key"] {
        assert!(
            ObservedProblem::try_from(malformed.to_owned()).is_err(),
            "{malformed}"
        );
    }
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
            evidence: vec!["fixture:x".to_owned()],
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
        reference: ReferenceProject::SchemaStore,
        identifier: CaseIdentifier::new(identifier),
        observation,
        differs_from_reference: differs,
    }
}

#[test]
fn comparison_separates_current_stale_resolved_and_unrecorded_cases() {
    let rejected_by_rust = observation(
        ReferenceExpectation::Accepted,
        RustVerdict::Rejected(vec![problem("lowering/unknown-key")]),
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
    let tally = report.tallies[&ReferenceProject::SchemaStore];
    assert_eq!(
        (tally.cases, tally.agreements, tally.differences),
        (6, 3, 3)
    );
    assert_eq!(
        report
            .unrecorded_differences
            .keys()
            .map(CaseIdentifier::as_str)
            .collect::<Vec<_>>(),
        ["unrecorded"]
    );
    assert_eq!(report.stale_records.len(), 1);
    assert_eq!(report.stale_records[0].case.as_str(), "stale");
    assert_eq!(report.stale_records[0].observed, accepted_by_rust);
    assert_eq!(report.resolved_records, [CaseIdentifier::new("resolved")]);
    assert_eq!(
        report.records_without_case,
        [CaseIdentifier::new("missing")]
    );
    assert_eq!(report.duplicate_cases, [CaseIdentifier::new("agreement")]);
    assert_eq!(
        report.current_cases_by_category,
        BTreeMap::from([(
            (
                ReferenceProject::SchemaStore,
                AssessmentCategory::ActionlintGap
            ),
            1
        )])
    );
}

#[test]
fn recorded_differences_parse_from_json() {
    let recorded = parse_recorded_differences(
        r#"{"assessment_groups":[{"findings":[{"category":"unassessed","rationale":"Open question: which?"}],"cases":{"a/b":{"reference_expectation":"rejected","rust_verdict":{"rejected":["yaml-syntax/bad-indentation"]}}}}]}"#,
    )
    .unwrap();
    let only_group = &recorded.assessment_groups[0];
    assert_eq!(
        only_group.findings[0].category,
        AssessmentCategory::Unassessed
    );
    assert_eq!(
        only_group.cases[&CaseIdentifier::new("a/b")],
        observation(
            ReferenceExpectation::Rejected,
            RustVerdict::Rejected(vec![problem("yaml-syntax/bad-indentation")])
        )
    );
    for malformed in [
        r#"{"assessment_groups":[],"extra":1}"#,
        r#"{"assessment_groups":[{"findings":[{"category":"correct","rationale":"r"}],"cases":{}}]}"#,
        r#"{"assessment_groups":[{"findings":[],"cases":{"a":{"reference_expectation":"rejected","rust_verdict":{"rejected":["parsing/x"]}}}}]}"#,
    ] {
        assert!(
            matches!(
                parse_recorded_differences(malformed),
                Err(RecordedDifferencesError::MalformedJson { .. })
            ),
            "{malformed}"
        );
    }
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
    assert_eq!(validate_recorded_differences(&valid()), Ok(()));
    let mut without_cases = valid();
    without_cases.assessment_groups[0].cases.clear();
    let mut without_findings = valid();
    without_findings.assessment_groups[0].findings.clear();
    let mut blank_rationale = valid();
    blank_rationale.assessment_groups[0].findings[0].rationale = " ".to_owned();
    let mut without_evidence = valid();
    without_evidence.assessment_groups[0].findings[0]
        .evidence
        .clear();
    let mut blank_evidence = valid();
    blank_evidence.assessment_groups[0].findings[0].evidence = vec![" ".to_owned()];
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
            without_evidence,
            RecordedDifferencesError::AssessmentWithoutEvidence {
                group_index: 0,
                category: AssessmentCategory::ExtraLint,
            },
        ),
        (
            blank_evidence,
            RecordedDifferencesError::BlankEvidence { group_index: 0 },
        ),
        (
            duplicate_case,
            RecordedDifferencesError::CaseInMoreThanOneGroup {
                case: CaseIdentifier::new("case"),
            },
        ),
    ];
    for (recorded, expected) in expected_errors {
        assert_eq!(validate_recorded_differences(&recorded), Err(expected));
    }
    let mut unassessed_without_evidence = valid();
    unassessed_without_evidence.assessment_groups[0].findings[0].category =
        AssessmentCategory::Unassessed;
    unassessed_without_evidence.assessment_groups[0].findings[0]
        .evidence
        .clear();
    assert_eq!(
        validate_recorded_differences(&unassessed_without_evidence),
        Ok(())
    );
}

#[test]
fn a_missing_or_empty_checkout_is_an_error() {
    let missing =
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("missing-reference-checkout");
    let empty = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("empty-reference-checkout");
    std::fs::create_dir_all(&empty).unwrap();
    for reference in ReferenceProject::ALL {
        assert!(
            matches!(
                reference.load_cases_from(&missing),
                Err(AdapterError::MissingCheckout { .. })
            ),
            "{reference:?}"
        );
        assert!(
            matches!(
                reference.load_cases_from(&empty),
                Err(AdapterError::UnreadablePath { .. } | AdapterError::NoFixtureFiles { .. })
            ),
            "{reference:?}"
        );
    }
    assert!(matches!(
        read_recorded_differences(&missing),
        Err(RecordedDifferencesError::UnreadableFile { .. })
    ));
}

#[test]
fn a_workflow_or_action_manifest_without_a_yaml_document_is_rejected() {
    for input_kind in [InputKind::Workflow, InputKind::ActionManifest] {
        for input in ["", "# only a comment\n"] {
            assert_eq!(
                observe_rust_verdict(&case(input, input_kind, ComparisonContract::Acceptance))
                    .unwrap(),
                RustVerdict::Rejected(vec![problem("lowering/no-yaml-document")]),
                "{input:?}"
            );
        }
    }
    assert_eq!(
        observe_rust_verdict(&case(
            "",
            InputKind::YamlStream,
            ComparisonContract::Acceptance
        ))
        .unwrap(),
        RustVerdict::Accepted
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
        observe_rust_verdict(&case(input, input_kind, ComparisonContract::Acceptance)).unwrap()
    };
    assert_eq!(
        verdict(workflow, InputKind::Workflow),
        RustVerdict::Accepted
    );
    assert_eq!(
        verdict("[a:b]", InputKind::YamlStream),
        RustVerdict::Accepted
    );
    assert_eq!(
        verdict(manifest, InputKind::ActionManifest),
        RustVerdict::Rejected(vec![problem("yaml-syntax/colon-inside-flow-plain-scalar")])
    );
}
