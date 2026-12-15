use indoc::indoc;
use std::collections::{BTreeMap, BTreeSet};

use actionlint::report_rendering::{
    JsonBlocking, JsonByteSpan, JsonColumnUnit, JsonDiagnostic, JsonLocation, JsonPosition,
    JsonReport, JsonRuleDefect, JsonSeverity,
};
use actionlint::{
    CalendarDate, RunnerHostInputs, RunnerProviderChoice, RunnerTarget, WorkflowService,
    WorkflowServiceProblem,
};
use actionlint_conformance_testing::go_comparison::{
    CodedFindingPosition, ComparisonInputIdentifier, FindingDifferences, FindingPosition,
    GoAssessmentGroup, GoTestProject, InputTexts, RUST_CONFIGURATION_WITHOUT_SETTINGS,
    RecordedGoDifferences, RecordedGoDifferencesError, RecordedGoFinding, RecordedGoFindings,
    RecordedGoFindingsError, RecordedGoInput, RustCheckInputs, RustFinding, RustFindingsError,
    compare_with_recorded_go_differences, finding_differences, observe_rust_findings,
    parse_recorded_go_differences, pinned_upstream_actionlint_commit, read_input_texts,
    read_recorded_go_findings, rust_configuration_text, rust_findings_of_report,
    sha256_hexadecimal,
};
use actionlint_conformance_testing::go_comparison::{
    ComparisonPlugins, EnforcedPolicyFixture, FixtureGoArgumentError, GoTestProjectFile,
    RecordedGoCheckFlags, go_test_project, recorded_go_check_flags,
};
use actionlint_conformance_testing::reference_conformance::{
    AssessmentCategory, AssessmentFinding,
};

fn position(line: u32, rule: &str) -> FindingPosition {
    FindingPosition {
        file: None,
        line,
        column: 1,
        rule: rule.to_owned(),
    }
}

fn coded(position: FindingPosition, code: &str) -> CodedFindingPosition {
    CodedFindingPosition {
        position,
        code: code.to_owned(),
    }
}

fn uncoded(positions: &[FindingPosition]) -> Vec<CodedFindingPosition> {
    positions
        .iter()
        .map(|position| coded(position.clone(), "code"))
        .collect()
}

fn input(identifier: &str) -> ComparisonInputIdentifier {
    ComparisonInputIdentifier::new(identifier)
}

fn assessed(category: AssessmentCategory) -> AssessmentFinding {
    AssessmentFinding {
        category,
        rationale: "a reason".to_owned(),
        sources: vec!["source".to_owned()],
    }
}

#[test]
fn differences_are_multisets_of_positions() {
    let go = [position(1, "a"), position(1, "a"), position(2, "b")];
    let rust = [position(1, "a"), position(3, "c")];
    let differences = finding_differences(&go, &uncoded(&rust));
    similar_asserts::assert_eq!(actual: differences.only_go, expected: [position(1, "a"), position(2, "b")]);
    similar_asserts::assert_eq!(actual: differences.only_rust, expected: uncoded(&[position(3, "c")]));
    similar_asserts::assert_eq!(actual: differences.count(), expected: 3);
    similar_asserts::assert_eq!(
        actual: finding_differences(&rust, &uncoded(&rust)),
        expected: FindingDifferences::default()
    );
}

#[test]
fn a_go_rule_id_pairs_with_the_rule_that_reports_its_check_at_the_same_position() {
    let go = [
        position(1, "id"),
        position(2, "id"),
        position(3, "expression"),
    ];
    let rust = [
        position(1, "step-id"),
        FindingPosition {
            column: 5,
            ..position(2, "job-id")
        },
        position(3, "glob"),
    ];
    let differences = finding_differences(&go, &uncoded(&rust));
    similar_asserts::assert_eq!(
        actual: differences.only_go,
        expected: [position(2, "id"), position(3, "expression")]
    );
    similar_asserts::assert_eq!(
        actual: differences.only_rust,
        expected: uncoded(&[
            FindingPosition {
                column: 5,
                ..position(2, "job-id")
            },
            position(3, "glob")
        ])
    );
}

#[test]
fn a_finding_in_another_file_differs_from_one_in_the_input() {
    let elsewhere = FindingPosition {
        file: Some("other.yml".to_owned()),
        ..position(1, "a")
    };
    let differences = finding_differences(
        std::slice::from_ref(&elsewhere),
        &uncoded(&[position(1, "a")]),
    );
    similar_asserts::assert_eq!(actual: differences.only_go, expected: [elsewhere]);
    similar_asserts::assert_eq!(actual: differences.only_rust, expected: uncoded(&[position(1, "a")]));
}

#[test]
fn a_go_rule_mapped_to_one_code_pairs_only_with_a_rust_finding_of_that_code() {
    let go = [position(1, "permissions"), position(2, "permissions")];
    let rust = [
        coded(position(1, "syntax-check"), "unknown-key"),
        coded(position(2, "syntax-check"), "disallowed-value"),
    ];
    let differences = finding_differences(&go, &rust);
    similar_asserts::assert_eq!(actual: differences.only_go, expected: [position(1, "permissions")]);
    similar_asserts::assert_eq!(
        actual: differences.only_rust,
        expected: [coded(position(1, "syntax-check"), "unknown-key")]
    );
    let go = [position(1, "id")];
    let rust = [coded(position(1, "step-id"), "any-code-of-the-rule")];
    similar_asserts::assert_eq!(
        actual: finding_differences(&go, &rust),
        expected: FindingDifferences::default()
    );
}

fn recorded(groups: Vec<GoAssessmentGroup>) -> RecordedGoDifferences {
    RecordedGoDifferences {
        assessment_groups: groups,
    }
}

fn group(
    category: AssessmentCategory,
    differences: &[(&str, FindingDifferences)],
) -> GoAssessmentGroup {
    GoAssessmentGroup {
        findings: vec![assessed(category)],
        differences: differences
            .iter()
            .map(|(identifier, differences)| (input(identifier), differences.clone()))
            .collect(),
    }
}

fn only_go(positions: &[FindingPosition]) -> FindingDifferences {
    FindingDifferences {
        only_go: positions.to_vec(),
        only_rust: Vec::new(),
    }
}

fn only_rust(positions: &[FindingPosition]) -> FindingDifferences {
    FindingDifferences {
        only_go: Vec::new(),
        only_rust: uncoded(positions),
    }
}

#[test]
fn the_comparison_finds_unrecorded_stale_and_orphaned_records() {
    let observed = BTreeMap::from([
        (input("same"), FindingDifferences::default()),
        (
            input("split"),
            FindingDifferences {
                only_go: vec![position(1, "a")],
                only_rust: uncoded(&[position(1, "b")]),
            },
        ),
        (input("new"), only_go(&[position(4, "d")])),
        (input("partly-gone"), only_rust(&[position(5, "e")])),
    ]);
    let records = recorded(vec![
        group(
            AssessmentCategory::SameFindingDifferentRuleOrPosition,
            &[
                ("split", only_go(&[position(1, "a")])),
                (
                    "partly-gone",
                    only_rust(&[position(5, "e"), position(6, "e")]),
                ),
            ],
        ),
        group(
            AssessmentCategory::ReferenceGap,
            &[
                ("split", only_rust(&[position(1, "b")])),
                ("removed", only_go(&[position(9, "z")])),
            ],
        ),
    ]);
    let report = compare_with_recorded_go_differences(&observed, &records);
    similar_asserts::assert_eq!(actual: report.inputs, expected: 4);
    similar_asserts::assert_eq!(actual: report.matching_inputs, expected: 1);
    similar_asserts::assert_eq!(
        actual: report.unrecorded_differences,
        expected: BTreeMap::from([(input("new"), only_go(&[position(4, "d")]))])
    );
    similar_asserts::assert_eq!(
        actual: report.stale_records,
        expected: BTreeMap::from([(input("partly-gone"), only_rust(&[position(6, "e")]))])
    );
    similar_asserts::assert_eq!(actual: report.records_without_input, expected: [input("removed")]);
    similar_asserts::assert_eq!(
        actual: report.differences_by_category,
        expected: BTreeMap::from([
            (AssessmentCategory::SameFindingDifferentRuleOrPosition, 2),
            (AssessmentCategory::ReferenceGap, 1),
        ])
    );
    similar_asserts::assert_eq!(
        actual: report.differences_by_rule,
        expected: BTreeMap::from([
            ("a".to_owned(), 1),
            ("b".to_owned(), 1),
            ("d".to_owned(), 1),
            ("e".to_owned(), 1),
        ])
    );
}

fn parsed(groups: serde_json::Value) -> Result<RecordedGoDifferences, RecordedGoDifferencesError> {
    parse_recorded_go_differences(&serde_json::json!({ "assessment_groups": groups }).to_string())
}

#[test]
fn recorded_differences_are_validated() {
    let difference =
        serde_json::json!({ "input": { "only_go": [{ "line": 1, "column": 1, "rule": "a" }] } });
    let finding = serde_json::json!({ "category": "reference-gap", "rationale": "why", "sources": ["proof"] });
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{ "findings": [finding], "differences": difference }]))
            .map(drop),
        expected: Ok(())
    );
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{ "findings": [finding], "differences": {} }])),
        expected: Err(RecordedGoDifferencesError::GroupWithoutDifferences { group_index: 0 })
    );
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{ "findings": [], "differences": difference }])),
        expected: Err(RecordedGoDifferencesError::GroupWithoutFindings { group_index: 0 })
    );
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{ "findings": [finding], "differences": { "input": {} } }])),
        expected: Err(RecordedGoDifferencesError::InputWithoutDifferences {
            group_index: 0,
            input: input("input")
        })
    );
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{
            "findings": [{ "category": "reference-gap", "rationale": " ", "sources": ["proof"] }],
            "differences": difference
        }])),
        expected: Err(RecordedGoDifferencesError::BlankRationale { group_index: 0 })
    );
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{
            "findings": [{ "category": "reference-gap", "rationale": "why" }],
            "differences": difference
        }])),
        expected: Err(RecordedGoDifferencesError::AssessmentWithoutSources {
            group_index: 0,
            category: AssessmentCategory::ReferenceGap
        })
    );
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{
            "findings": [{ "category": "unassessed", "rationale": "not read yet" }],
            "differences": difference
        }]))
        .map(drop),
        expected: Ok(())
    );
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{
            "findings": [{ "category": "reference-gap", "rationale": "why", "sources": [""] }],
            "differences": difference
        }])),
        expected: Err(RecordedGoDifferencesError::BlankSource { group_index: 0 })
    );
    similar_asserts::assert_eq!(
        actual: parse_recorded_go_differences("{"),
        expected: Err(RecordedGoDifferencesError::MalformedJson { line: 1, column: 1 })
    );
}

#[test]
fn an_only_rust_record_names_the_code_of_its_finding() {
    let finding =
        serde_json::json!({ "category": "extra-lint", "rationale": "why", "sources": ["proof"] });
    let with_code = serde_json::json!({ "line": 1, "column": 1, "rule": "a", "code": "b" });
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{
            "findings": [finding],
            "differences": { "input": { "only_rust": [with_code] } }
        }]))
        .map(|recorded| recorded.assessment_groups[0].differences[&input("input")].clone()),
        expected: Ok(FindingDifferences {
            only_go: Vec::new(),
            only_rust: vec![coded(position(1, "a"), "b")],
        })
    );
    similar_asserts::assert_eq!(
        actual: parsed(serde_json::json!([{
            "findings": [finding],
            "differences": { "input": { "only_rust": [{ "line": 1, "column": 1, "rule": "a" }] } }
        }]))
        .map(drop),
        expected: Err(RecordedGoDifferencesError::MalformedJson { line: 1, column: 92 })
    );
}

const MISE_CONFIGURATION: &str = r#"
[bootstrap.repos]
"upstream/actionlint" = {
  url = "https://github.com/kjanat/actionlint.git",
  ref = "603c16478d8ab8e98119a4743af5b6a55dbcae88",
  filter = "blob:none"
}
"#;

fn recorded_findings(commit: &str) -> RecordedGoFindings {
    RecordedGoFindings {
        upstream_actionlint_commit: commit.to_owned(),
        go_arguments: Vec::new(),
        assessment_date: "2026-12-08".to_owned(),
        inputs: Vec::new(),
    }
}

#[test]
fn the_pinned_go_commit_comes_from_the_mise_configuration() {
    similar_asserts::assert_eq!(
        actual: pinned_upstream_actionlint_commit(MISE_CONFIGURATION),
        expected: Ok("603c16478d8ab8e98119a4743af5b6a55dbcae88".to_owned())
    );
    for configuration in [
        indoc! {r#"
        [tools]
        node = "26"
    "#},
        "not toml [",
    ] {
        similar_asserts::assert_eq!(
            actual: pinned_upstream_actionlint_commit(configuration),
            expected: Err(RecordedGoFindingsError::MiseConfigurationWithoutUpstreamPin)
        );
    }
}

#[test]
fn input_texts_must_match_the_recorded_hashes() {
    let fixture = ProjectFixture::new("recorded-input-texts");
    fixture.write("workflow.yml", b"on: push\n");
    fixture.write("configuration.yml", b"x: 1\n");
    let directory = fixture.0.clone();
    let recorded = RecordedGoInput {
        id: input("bounded/workflow.yml"),
        source: "workflow.yml".to_owned(),
        source_sha256: sha256_hexadecimal("on: push\n"),
        configuration: Some("configuration.yml".to_owned()),
        configuration_sha256: Some(sha256_hexadecimal("x: 1\n")),
        fixture_go_arguments: vec!["--runner-as-of".to_owned(), "2026-06-01".to_owned()],
        findings: Vec::new(),
    };
    let texts = read_input_texts(&directory, &recorded).unwrap();
    similar_asserts::assert_eq!(actual: texts.source, expected: "on: push\n");
    similar_asserts::assert_eq!(actual: texts.configuration.as_deref(), expected: Some("x: 1\n"));
    let changed_configuration = RecordedGoInput {
        configuration_sha256: Some(sha256_hexadecimal("x: 2\n")),
        ..recorded.clone()
    };
    similar_asserts::assert_eq!(
        actual: read_input_texts(&directory, &changed_configuration).err(),
        expected: Some(RecordedGoFindingsError::InputTextChangedSinceRecording {
            input: input("bounded/workflow.yml"),
            path: "configuration.yml".to_owned()
        })
    );
    let missing = RecordedGoInput {
        source: "missing.yml".to_owned(),
        configuration: None,
        configuration_sha256: None,
        ..recorded
    };
    similar_asserts::assert_eq!(
        actual: read_input_texts(&directory, &missing).err(),
        expected: Some(RecordedGoFindingsError::UnreadableFile {
            path: directory.join("missing.yml"),
            error_kind: std::io::ErrorKind::NotFound
        })
    );
    let twice = RecordedGoFindings {
        inputs: vec![missing.clone(), missing],
        ..recorded_findings("603c16478d8ab8e98119a4743af5b6a55dbcae88")
    };
    fixture.write(
        "twice.json",
        serde_json::to_string(&twice).unwrap().as_bytes(),
    );
    similar_asserts::assert_eq!(
        actual: read_recorded_go_findings(&directory.join("twice.json")),
        expected: Err(RecordedGoFindingsError::InputRecordedTwice {
            input: input("bounded/workflow.yml")
        })
    );
    fixture.write("malformed.json", b"{");
    similar_asserts::assert_eq!(
        actual: read_recorded_go_findings(&directory.join("malformed.json")),
        expected: Err(RecordedGoFindingsError::MalformedJson { line: 1, column: 1 })
    );
}

#[test]
fn a_recorded_go_finding_compares_by_file_line_column_and_rule() {
    let finding = RecordedGoFinding {
        file: Some("other.yml".to_owned()),
        line: 3,
        column: 4,
        rule: "events".to_owned(),
        code: Some("unknown-event".to_owned()),
        message: "text".to_owned(),
    };
    similar_asserts::assert_eq!(
        actual: finding.position(),
        expected: FindingPosition {
            file: Some("other.yml".to_owned()),
            line: 3,
            column: 4,
            rule: "events".to_owned()
        }
    );
}

#[test]
fn the_rust_check_runs_offline_on_the_input_with_the_configuration_of_the_fixture_only() {
    let fixture_configuration = indoc! {r#"
        lint:
          rules:
            suspicious:
              coercion: on
    "#};
    similar_asserts::assert_eq!(
        actual: rust_configuration_text(Some(fixture_configuration)),
        expected: fixture_configuration
    );
    similar_asserts::assert_eq!(
        actual: rust_configuration_text(None),
        expected: RUST_CONFIGURATION_WITHOUT_SETTINGS
    );
    let texts = InputTexts {
        source: indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ unknown.value }}
                  - uses: owner/repository@v1
        "#}
        .to_owned(),
        configuration: None,
    };
    let findings = observe_rust_findings(
        &input("bounded/workflow.yml"),
        &texts,
        &GoTestProject::InputAlone,
        &RustCheckInputs::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .filter(|finding| {
                ["expression-reference", "rshellcheck"].contains(&finding.position.rule.as_str())
            })
            .map(|finding| (finding.position.rule.as_str(), finding.position.file.as_deref()))
            .collect::<Vec<_>>(),
        expected: [("expression-reference", None)]
    );
}

fn report_with(diagnostics: Vec<JsonDiagnostic>, rule_defects: Vec<JsonRuleDefect>) -> JsonReport {
    JsonReport {
        column_unit: JsonColumnUnit::UnicodeScalarValues,
        complete: true,
        reasons_for_incompleteness: Vec::new(),
        diagnostics,
        rule_defects,
        checked_files: 1,
        hidden_remote_findings: 0,
    }
}

fn diagnostic_at(file: Option<&str>, start: Option<JsonPosition>) -> JsonDiagnostic {
    JsonDiagnostic {
        rule: "events".to_owned(),
        code: "code".to_owned(),
        severity: JsonSeverity::Error,
        message: "text".to_owned(),
        help: None,
        location: JsonLocation {
            file: file.map(str::to_owned),
            byte_span: JsonByteSpan { start: 0, end: 0 },
            start,
            end: start,
        },
        reported_through: Vec::new(),
        fixes: Vec::new(),
        blocking: JsonBlocking::BlocksTheCheck,
        lifecycle: None,
    }
}

#[test]
fn a_report_becomes_findings_unless_it_has_rule_defects_or_unplaced_diagnostics() {
    let identifier = input("bounded/workflow.yml");
    let position = Some(JsonPosition { line: 2, column: 3 });
    let findings = rust_findings_of_report(
        &identifier,
        report_with(
            vec![
                diagnostic_at(Some("inputs/bounded/workflow.yml"), position),
                diagnostic_at(Some("actionlint.yaml"), position),
            ],
            Vec::new(),
        ),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.position.file.as_deref())
            .collect::<Vec<_>>(),
        expected: [None, Some("actionlint.yaml")]
    );
    similar_asserts::assert_eq!(actual: findings[0].message, expected: "text");
    similar_asserts::assert_eq!(
        actual: rust_findings_of_report(
            &identifier,
            report_with(
                Vec::new(),
                vec![JsonRuleDefect::UndeclaredCode {
                    rule: "events".to_owned(),
                    code: "undeclared".to_owned(),
                }],
            ),
        ),
        expected: Err(RustFindingsError::RuleDefects {
            input: identifier.clone(),
            defects: 1
        })
    );
    similar_asserts::assert_eq!(
        actual: rust_findings_of_report(
            &identifier,
            report_with(vec![diagnostic_at(None, None)], Vec::new())
        ),
        expected: Err(RustFindingsError::DiagnosticWithoutPosition {
            input: identifier,
            rule: "events".to_owned()
        })
    );
}

struct ProjectFixture(std::path::PathBuf);

impl ProjectFixture {
    fn new(name: &str) -> Self {
        let directory = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        match std::fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        Self(directory)
    }

    fn write(&self, relative: &str, bytes: &[u8]) {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

impl Drop for ProjectFixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

const FIXTURES: &str = "internal/development/tests/integration/workflow/testdata";

fn recorded_input(id: &str, source: &str) -> RecordedGoInput {
    RecordedGoInput {
        id: input(id),
        source: source.to_owned(),
        source_sha256: String::new(),
        configuration: None,
        configuration_sha256: None,
        fixture_go_arguments: Vec::new(),
        findings: Vec::new(),
    }
}

fn project_paths(project: &GoTestProject) -> (Option<&str>, Vec<&str>) {
    match project {
        GoTestProject::RepositoryDirectory { directory, files } => (
            Some(directory.as_str()),
            files.iter().map(|file| file.path.as_str()).collect(),
        ),
        GoTestProject::InputAlone => (None, Vec::new()),
    }
}

#[test]
fn the_comparison_supplies_the_project_directory_the_go_fixture_test_loads() {
    let fixture = ProjectFixture::new("go-test-projects");
    fixture.write(
        &format!("checkout/{FIXTURES}/projects/calls/workflows/test.yaml"),
        b"on: push\n",
    );
    fixture.write(
        &format!("checkout/{FIXTURES}/projects/calls/workflows/reusable.yaml"),
        b"on: workflow_call\n",
    );
    fixture.write(
        &format!("checkout/{FIXTURES}/ok/.github/actions/example/action.yml"),
        b"name: n\n",
    );
    fixture.write(
        &format!("checkout/{FIXTURES}/ok/single.yaml"),
        b"on: push\n",
    );
    fixture.write(
        &format!("checkout/{FIXTURES}/err/single.yaml"),
        b"on: push\n",
    );
    let project_id = format!("{FIXTURES}/projects/calls/workflows/test.yaml");
    let project = go_test_project(
        &fixture.0,
        &recorded_input(&project_id, &format!("checkout/{project_id}")),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: project_paths(&project),
        expected: (
            Some(format!("{FIXTURES}/projects/calls").as_str()),
            vec!["workflows/reusable.yaml", "workflows/test.yaml"]
        )
    );
    let ok_id = format!("{FIXTURES}/ok/single.yaml");
    let ok = go_test_project(
        &fixture.0,
        &recorded_input(&ok_id, &format!("checkout/{ok_id}")),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: project_paths(&ok),
        expected: (
            Some(format!("{FIXTURES}/ok").as_str()),
            vec![".github/actions/example/action.yml"]
        )
    );
    let err_id = format!("{FIXTURES}/err/single.yaml");
    let err = go_test_project(
        &fixture.0,
        &recorded_input(&err_id, &format!("checkout/{err_id}")),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: project_paths(&err),
        expected: (Some(format!("{FIXTURES}/err").as_str()), Vec::new())
    );
    for alone in [
        recorded_input("bounded/workflow.yml", "checkout/bounded/workflow.yml"),
        recorded_input(&ok_id, "elsewhere/single.yaml"),
        recorded_input(&format!("{FIXTURES}/projects/calls"), "checkout/calls"),
    ] {
        similar_asserts::assert_eq!(
            actual: go_test_project(&fixture.0, &alone).unwrap(),
            expected: GoTestProject::InputAlone
        );
    }
    fixture.write(
        &format!("checkout/{FIXTURES}/examples/.github"),
        b"a file\n",
    );
    fixture.write(
        &format!("checkout/{FIXTURES}/projects/latin1/workflows/test.yaml"),
        &[0xff],
    );
    let unreadable_project = |id: String| {
        let project = go_test_project(&fixture.0, &recorded_input(&id, &format!("checkout/{id}")));
        (id, project)
    };
    similar_asserts::assert_eq!(
        actual: [
            unreadable_project(format!("{FIXTURES}/examples/single.yaml")),
            unreadable_project(format!("{FIXTURES}/projects/latin1/workflows/test.yaml")),
        ],
        expected: [
            (
                format!("{FIXTURES}/examples/single.yaml"),
                Err(RecordedGoFindingsError::UnreadableFile {
                    path: fixture.0.join(format!("checkout/{FIXTURES}/examples/.github")),
                    error_kind: std::io::ErrorKind::NotADirectory,
                }),
            ),
            (
                format!("{FIXTURES}/projects/latin1/workflows/test.yaml"),
                Err(RecordedGoFindingsError::UnreadableFile {
                    path: fixture
                        .0
                        .join(format!("checkout/{FIXTURES}/projects/latin1/workflows/test.yaml")),
                    error_kind: std::io::ErrorKind::InvalidData,
                }),
            ),
        ]
    );
}

#[test]
fn a_bounded_fixture_under_a_workflows_directory_is_a_project_of_that_directory() {
    let fixture = ProjectFixture::new("bounded-projects");
    for file in ["caller.yml", "callee.yml"] {
        fixture.write(
            &format!("tests/fixtures/go-codes/workflow-call/call/.github/workflows/{file}"),
            b"on: push\n",
        );
    }
    let project = go_test_project(
        &fixture.0,
        &recorded_input(
            "bounded/go-codes/workflow-call/call/.github/workflows/caller.yml",
            "tests/fixtures/go-codes/workflow-call/call/.github/workflows/caller.yml",
        ),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: project_paths(&project),
        expected: (
            Some("bounded/go-codes/workflow-call/call"),
            vec![
                ".github/workflows/callee.yml",
                ".github/workflows/caller.yml"
            ]
        )
    );
    similar_asserts::assert_eq!(
        actual: go_test_project(
            &fixture.0,
            &recorded_input(
                "bounded/go-codes/workflow-call/alone.yml",
                "tests/fixtures/go-codes/workflow-call/alone.yml",
            ),
        )
        .unwrap(),
        expected: GoTestProject::InputAlone
    );
}

#[test]
fn findings_in_other_files_of_a_go_test_project_stay_outside_the_comparison() {
    let texts = InputTexts {
        source: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./workflows/reusable.yaml
                with:
                  undeclared: x
              missing:
                uses: ./workflows/missing.yaml
        "#}
        .to_owned(),
        configuration: None,
    };
    let project = GoTestProject::RepositoryDirectory {
        directory: "fixtures/project".to_owned(),
        files: vec![GoTestProjectFile {
            path: "workflows/reusable.yaml".to_owned(),
            text: indoc! {r#"
                on: workflow_call
                jobs:
                  job:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo ${{ unknown.value }}
            "#}
            .to_owned(),
        }],
    };
    let findings = observe_rust_findings(
        &input("fixtures/project/workflows/test.yaml"),
        &texts,
        &project,
        &RustCheckInputs::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.position.file.as_deref())
            .collect::<BTreeSet<_>>(),
        expected: BTreeSet::from([None])
    );
    let workflow_call_codes = |findings: &[RustFinding]| {
        findings
            .iter()
            .filter(|finding| finding.position.rule == "workflow-call")
            .map(|finding| finding.code.clone())
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: workflow_call_codes(&findings),
        expected: ["input-not-declared-by-workflow", "reusable-workflow-file-not-found"]
    );
    let alone = observe_rust_findings(
        &input("fixtures/project/workflows/test.yaml"),
        &texts,
        &GoTestProject::InputAlone,
        &RustCheckInputs::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: workflow_call_codes(&alone),
        expected: Vec::<String>::new()
    );
}

fn arguments(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| (*text).to_owned()).collect()
}

#[test]
fn the_runner_inputs_of_an_input_come_from_the_recording_date_and_its_go_arguments() {
    let fixture = ProjectFixture::new("recorded-runner-inputs");
    fixture.write("tests/fixtures/runners/snapshot.json", b"{}");
    let directory = fixture.0.clone();
    let workflow = input("bounded/workflow.yml");
    let runner_inputs = |go_arguments: &[&str]| {
        recorded_go_check_flags(
            &directory,
            &workflow,
            "2026-12-08",
            &arguments(go_arguments),
        )
        .map(|flags| flags.runner_host_inputs)
    };
    similar_asserts::assert_eq!(
        actual: [
            runner_inputs(&[]),
            runner_inputs(&[
                "--as-of",
                "2026-09-01",
                "--runner-provider",
                "snapshot",
                "--runner-scope",
                "octo-org/example",
                "--runner-snapshot",
                "fixture:runners/snapshot.json",
            ]),
            runner_inputs(&["--runner-as-of", "2026-11-20", "--runner-provider", "github"]),
            runner_inputs(&[
                "--runner-target",
                "custom",
                "--runner-service",
                "ghes",
                "--runner-service-version",
                "3.14",
            ]),
            runner_inputs(&["--runner-target", "github", "--runner-service", "unknown"]),
        ],
        expected: [
            Ok(RunnerHostInputs {
                assessment_date: CalendarDate::parse("2026-12-08"),
                ..RunnerHostInputs::default()
            }),
            Ok(RunnerHostInputs {
                assessment_date: CalendarDate::parse("2026-09-01"),
                provider: RunnerProviderChoice::RunnerInventorySnapshot,
                scope: Some("octo-org/example".to_owned()),
                snapshot_text: Some("{}".to_owned()),
                ..RunnerHostInputs::default()
            }),
            Ok(RunnerHostInputs {
                assessment_date: CalendarDate::parse("2026-11-20"),
                ..RunnerHostInputs::default()
            }),
            Ok(RunnerHostInputs {
                assessment_date: CalendarDate::parse("2026-12-08"),
                target: RunnerTarget::Other("custom".to_owned()),
                service: WorkflowService::parse("ghes", "3.14").ok(),
                ..RunnerHostInputs::default()
            }),
            Ok(RunnerHostInputs {
                assessment_date: CalendarDate::parse("2026-12-08"),
                service: Some(WorkflowService::Unknown),
                ..RunnerHostInputs::default()
            }),
        ]
    );
    similar_asserts::assert_eq!(
        actual: [
            runner_inputs(&["--runner-queue", "github"]),
            runner_inputs(&["--runner-service-version", "3.14"]),
            runner_inputs(&["--runner-scope"]),
            runner_inputs(&["--as-of", "2026-02-30"]),
            runner_inputs(&["--runner-snapshot", "fixture:runners/missing.json"]),
        ],
        expected: [
            Err(FixtureGoArgumentError::UnknownArgument {
                input: workflow.clone(),
                argument: "--runner-queue github".to_owned(),
            }),
            Err(FixtureGoArgumentError::InvalidService {
                input: workflow.clone(),
                problem: WorkflowServiceProblem::VersionWithoutEnterpriseServer {
                    kind: String::new(),
                },
            }),
            Err(FixtureGoArgumentError::MissingValue {
                input: workflow.clone(),
                flag: "--runner-scope".to_owned(),
            }),
            Err(FixtureGoArgumentError::InvalidDate {
                input: workflow.clone(),
                text: "2026-02-30".to_owned(),
            }),
            Err(FixtureGoArgumentError::UnreadableFixtureFile {
                input: workflow.clone(),
                path: directory.join("tests/fixtures/runners/missing.json"),
                error_kind: std::io::ErrorKind::NotFound,
            }),
        ]
    );
}

const ENFORCED_RUNTIME_NOTICE: &str = indoc! {r#"
    lint:
      lifecycle:
        policies:
          - id: runtime-notice
            description: Require a notice before support ends.
            match: { subjects: [language-runtimes], events: [support-ends] }
            notifications: [{ starts: { before: 600d }, severity: error }]
"#};

const EXTENDING_POLICY: &str = "extends: [../shared/runtime-notice.yml]\n";

#[test]
fn an_enforce_policy_argument_names_a_fixture_file_and_the_rust_check_reads_its_chain() {
    let fixture = ProjectFixture::new("recorded-enforced-policies");
    fixture.write(
        "tests/fixtures/shared/runtime-notice.yml",
        ENFORCED_RUNTIME_NOTICE.as_bytes(),
    );
    fixture.write(
        "tests/fixtures/policies/extending.yml",
        EXTENDING_POLICY.as_bytes(),
    );
    let directory = fixture.0.clone();
    let workflow = input("bounded/workflow.yml");
    let flags = |go_arguments: &[&str]| {
        recorded_go_check_flags(
            &directory,
            &workflow,
            "2026-12-08",
            &arguments(go_arguments),
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            flags(&["--enforce-policy", "fixture:policies/extending.yml"]),
            flags(&["--enforce-policy", "policies/extending.yml"]),
            flags(&["--enforce-policy", "fixture:policies/missing.yml"]),
        ],
        expected: [
            Ok(RecordedGoCheckFlags {
                runner_host_inputs: RunnerHostInputs {
                    assessment_date: CalendarDate::parse("2026-12-08"),
                    ..RunnerHostInputs::default()
                },
                enforced_lifecycle_policies: vec![EnforcedPolicyFixture {
                    path: "policies/extending.yml".to_owned(),
                    chain: vec![
                        GoTestProjectFile {
                            path: "policies/extending.yml".to_owned(),
                            text: EXTENDING_POLICY.to_owned(),
                        },
                        GoTestProjectFile {
                            path: "shared/runtime-notice.yml".to_owned(),
                            text: ENFORCED_RUNTIME_NOTICE.to_owned(),
                        },
                    ],
                }],
            }),
            Err(FixtureGoArgumentError::EnforcedPolicyOutsideFixtures {
                input: workflow.clone(),
                value: "policies/extending.yml".to_owned(),
            }),
            Err(FixtureGoArgumentError::UnreadableFixtureFile {
                input: workflow.clone(),
                path: directory.join("tests/fixtures/policies/missing.yml"),
                error_kind: std::io::ErrorKind::NotFound,
            }),
        ]
    );
    let texts = InputTexts {
        source: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/setup-node@v4
                    with:
                      node-version: 24
        "#}
        .to_owned(),
        configuration: None,
    };
    let runtime_lifecycle_codes = |enforced_lifecycle_policies: Vec<EnforcedPolicyFixture>| {
        observe_rust_findings(
            &workflow,
            &texts,
            &GoTestProject::InputAlone,
            &RustCheckInputs {
                runner_host_inputs: RunnerHostInputs {
                    assessment_date: CalendarDate::parse("2026-12-08"),
                    ..RunnerHostInputs::default()
                },
                enforced_lifecycle_policies,
                plugins: None,
            },
        )
        .unwrap()
        .into_iter()
        .filter(|finding| finding.position.rule == "runtime-lifecycle")
        .map(|finding| finding.code)
        .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [
            runtime_lifecycle_codes(Vec::new()),
            runtime_lifecycle_codes(
                flags(&["--enforce-policy", "fixture:policies/extending.yml"])
                    .unwrap()
                    .enforced_lifecycle_policies
            ),
        ],
        expected: [Vec::new(), vec!["support-ends".to_owned()]]
    );
}

#[test]
fn the_rust_check_of_an_input_takes_its_runner_inputs_and_runs_errexit_status_without_shellcheck() {
    let texts = InputTexts {
        source: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              test:
                runs-on: [self-hosted, linux, tpu]
                steps:
                  - shell: bash
                    run: |
                      make
                      echo $?
        "#}
        .to_owned(),
        configuration: Some(
            indoc! {r#"
                lint:
                  rules:
                    suspicious:
                      errexit-status: warn
            "#}
            .to_owned(),
        ),
    };
    let check_inputs = RustCheckInputs {
        runner_host_inputs: RunnerHostInputs {
            assessment_date: CalendarDate::parse("2026-12-08"),
            provider: RunnerProviderChoice::RunnerInventorySnapshot,
            scope: Some("octo-org/example".to_owned()),
            snapshot_text: Some(
                r#"{"content": {"runners": [{"name": "builder", "labels": ["self-hosted", "linux", "gpu"]}]}, "scope": "octo-org/example", "freshness": "fresh", "complete": true}"#
                    .to_owned(),
            ),
            ..RunnerHostInputs::default()
        },
        enforced_lifecycle_policies: Vec::new(),
        plugins: Some(ComparisonPlugins::rshellcheck(
            &std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("../wasm32-wasip2/release"),
        )),
    };
    let findings = observe_rust_findings(
        &input("bounded/workflow.yml"),
        &texts,
        &GoTestProject::InputAlone,
        &check_inputs,
    )
    .unwrap();
    let rules_and_codes: BTreeSet<(String, String)> = findings
        .iter()
        .map(|finding| (finding.position.rule.clone(), finding.code.clone()))
        .collect();
    similar_asserts::assert_eq!(
        actual: [
            ("runner-label", "no-runner-matches-inventory"),
            ("rshellcheck:errexit-status", "status-read-after-errexit-command"),
            ("rshellcheck", "SC2086"),
        ]
        .map(|(rule, code)| rules_and_codes.contains(&(rule.to_owned(), code.to_owned()))),
        expected: [true, true, false]
    );
}
