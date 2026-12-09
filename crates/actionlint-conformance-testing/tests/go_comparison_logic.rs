use indoc::indoc;
use std::collections::BTreeMap;

use actionlint::report_rendering::{
    JsonBlocking, JsonByteSpan, JsonColumnUnit, JsonDiagnostic, JsonLocation, JsonPosition,
    JsonReport, JsonRuleDefect, JsonSeverity,
};
use actionlint_conformance_testing::go_comparison::{
    CodedFindingPosition, ComparisonInputIdentifier, FindingDifferences, FindingPosition,
    GoAssessmentGroup, GoTestProject, InputTexts, RUST_CONFIGURATION_DISABLING_SHELLCHECK,
    RecordedGoDifferences, RecordedGoDifferencesError, RecordedGoFinding, RecordedGoFindings,
    RecordedGoFindingsError, RecordedGoInput, RustFindingsError, check_recorded_commit_against_pin,
    compare_with_recorded_go_differences, finding_differences, observe_rust_findings,
    parse_recorded_go_differences, pinned_upstream_actionlint_commit, read_input_texts,
    read_recorded_go_findings, rust_configuration_text, rust_findings_of_report,
    sha256_hexadecimal,
};
use actionlint_conformance_testing::go_comparison::{GoTestProjectFile, go_test_project};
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
        evidence: vec!["evidence".to_owned()],
    }
}

#[test]
fn differences_are_multisets_of_positions() {
    let go = [position(1, "a"), position(1, "a"), position(2, "b")];
    let rust = [position(1, "a"), position(3, "c")];
    let differences = finding_differences(&go, &uncoded(&rust));
    assert_eq!(differences.only_go, [position(1, "a"), position(2, "b")]);
    assert_eq!(differences.only_rust, [position(3, "c")]);
    assert_eq!(differences.count(), 3);
    assert!(finding_differences(&rust, &uncoded(&rust)).is_empty());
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
    assert_eq!(
        differences.only_go,
        [position(2, "id"), position(3, "expression")]
    );
    assert_eq!(
        differences.only_rust,
        [
            FindingPosition {
                column: 5,
                ..position(2, "job-id")
            },
            position(3, "glob")
        ]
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
    assert_eq!(differences.only_go, [elsewhere]);
    assert_eq!(differences.only_rust, [position(1, "a")]);
}

#[test]
fn a_go_rule_mapped_to_one_code_pairs_only_with_a_rust_finding_of_that_code() {
    let go = [position(1, "permissions"), position(2, "permissions")];
    let rust = [
        coded(position(1, "syntax-check"), "unknown-key"),
        coded(position(2, "syntax-check"), "disallowed-value"),
    ];
    let differences = finding_differences(&go, &rust);
    assert_eq!(differences.only_go, [position(1, "permissions")]);
    assert_eq!(differences.only_rust, [position(1, "syntax-check")]);
    let go = [position(1, "id")];
    let rust = [coded(position(1, "step-id"), "any-code-of-the-rule")];
    assert!(finding_differences(&go, &rust).is_empty());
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
        only_rust: positions.to_vec(),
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
                only_rust: vec![position(1, "b")],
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
    assert_eq!(report.inputs, 4);
    assert_eq!(report.matching_inputs, 1);
    assert_eq!(
        report.unrecorded_differences,
        BTreeMap::from([(input("new"), only_go(&[position(4, "d")]))])
    );
    assert_eq!(
        report.stale_records,
        BTreeMap::from([(input("partly-gone"), only_rust(&[position(6, "e")]))])
    );
    assert_eq!(report.records_without_input, [input("removed")]);
    assert_eq!(
        report.differences_by_category,
        BTreeMap::from([
            (AssessmentCategory::SameFindingDifferentRuleOrPosition, 2),
            (AssessmentCategory::ReferenceGap, 1),
        ])
    );
    assert_eq!(
        report.differences_by_rule,
        BTreeMap::from([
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
    let finding = serde_json::json!({ "category": "reference-gap", "rationale": "why", "evidence": ["proof"] });
    assert!(
        parsed(serde_json::json!([{ "findings": [finding], "differences": difference }])).is_ok()
    );
    assert_eq!(
        parsed(serde_json::json!([{ "findings": [finding], "differences": {} }])),
        Err(RecordedGoDifferencesError::GroupWithoutDifferences { group_index: 0 })
    );
    assert_eq!(
        parsed(serde_json::json!([{ "findings": [], "differences": difference }])),
        Err(RecordedGoDifferencesError::GroupWithoutFindings { group_index: 0 })
    );
    assert_eq!(
        parsed(serde_json::json!([{ "findings": [finding], "differences": { "input": {} } }])),
        Err(RecordedGoDifferencesError::InputWithoutDifferences {
            group_index: 0,
            input: input("input")
        })
    );
    assert_eq!(
        parsed(serde_json::json!([{
            "findings": [{ "category": "reference-gap", "rationale": " ", "evidence": ["proof"] }],
            "differences": difference
        }])),
        Err(RecordedGoDifferencesError::BlankRationale { group_index: 0 })
    );
    assert_eq!(
        parsed(serde_json::json!([{
            "findings": [{ "category": "reference-gap", "rationale": "why" }],
            "differences": difference
        }])),
        Err(RecordedGoDifferencesError::AssessmentWithoutEvidence {
            group_index: 0,
            category: AssessmentCategory::ReferenceGap
        })
    );
    assert!(
        parsed(serde_json::json!([{
            "findings": [{ "category": "unassessed", "rationale": "not read yet" }],
            "differences": difference
        }]))
        .is_ok()
    );
    assert_eq!(
        parsed(serde_json::json!([{
            "findings": [{ "category": "reference-gap", "rationale": "why", "evidence": [""] }],
            "differences": difference
        }])),
        Err(RecordedGoDifferencesError::BlankEvidence { group_index: 0 })
    );
    assert!(matches!(
        parse_recorded_go_differences("{"),
        Err(RecordedGoDifferencesError::MalformedJson { .. })
    ));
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
fn the_recorded_commit_must_be_the_pinned_commit() {
    assert_eq!(
        pinned_upstream_actionlint_commit(MISE_CONFIGURATION),
        Ok("603c16478d8ab8e98119a4743af5b6a55dbcae88".to_owned())
    );
    assert_eq!(
        check_recorded_commit_against_pin(
            &recorded_findings("603c16478d8ab8e98119a4743af5b6a55dbcae88"),
            MISE_CONFIGURATION
        ),
        Ok(())
    );
    assert_eq!(
        check_recorded_commit_against_pin(&recorded_findings("0000"), MISE_CONFIGURATION),
        Err(RecordedGoFindingsError::RecordedCommitDiffersFromPin {
            recorded: "0000".to_owned(),
            pinned: "603c16478d8ab8e98119a4743af5b6a55dbcae88".to_owned()
        })
    );
    for configuration in [
        indoc! {r#"
        [tools]
        node = "26"
    "#},
        "not toml [",
    ] {
        assert_eq!(
            pinned_upstream_actionlint_commit(configuration),
            Err(RecordedGoFindingsError::MiseConfigurationWithoutUpstreamPin)
        );
    }
}

#[test]
fn input_texts_must_match_the_recorded_hashes() {
    let directory = std::env::temp_dir().join(format!(
        "actionlint-go-comparison-logic-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("workflow.yml"), "on: push\n").unwrap();
    std::fs::write(directory.join("configuration.yml"), "x: 1\n").unwrap();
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
    assert_eq!(texts.source, "on: push\n");
    assert_eq!(texts.configuration.as_deref(), Some("x: 1\n"));
    let changed_configuration = RecordedGoInput {
        configuration_sha256: Some(sha256_hexadecimal("x: 2\n")),
        ..recorded.clone()
    };
    assert_eq!(
        read_input_texts(&directory, &changed_configuration).err(),
        Some(RecordedGoFindingsError::InputTextChangedSinceRecording {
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
    assert!(matches!(
        read_input_texts(&directory, &missing),
        Err(RecordedGoFindingsError::UnreadableFile { .. })
    ));
    let twice = RecordedGoFindings {
        inputs: vec![missing.clone(), missing],
        ..recorded_findings("603c16478d8ab8e98119a4743af5b6a55dbcae88")
    };
    std::fs::write(
        directory.join("twice.json"),
        serde_json::to_string(&twice).unwrap(),
    )
    .unwrap();
    assert_eq!(
        read_recorded_go_findings(&directory.join("twice.json")),
        Err(RecordedGoFindingsError::InputRecordedTwice {
            input: input("bounded/workflow.yml")
        })
    );
    std::fs::write(directory.join("malformed.json"), "{").unwrap();
    assert!(matches!(
        read_recorded_go_findings(&directory.join("malformed.json")),
        Err(RecordedGoFindingsError::MalformedJson { .. })
    ));
    std::fs::remove_dir_all(&directory).unwrap();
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
    assert_eq!(
        finding.position(),
        FindingPosition {
            file: Some("other.yml".to_owned()),
            line: 3,
            column: 4,
            rule: "events".to_owned()
        }
    );
}

#[test]
fn the_rust_check_runs_offline_on_the_input_with_shellcheck_disabled() {
    let fixture_configuration = indoc! {r#"
        lint:
          rules:
            disable: [shellcheck]
            suspicious:
              coercion: on
    "#};
    assert_eq!(
        rust_configuration_text(Some(fixture_configuration)),
        fixture_configuration
    );
    assert_eq!(
        rust_configuration_text(None),
        RUST_CONFIGURATION_DISABLING_SHELLCHECK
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
    )
    .unwrap();
    let rules: Vec<(&str, Option<&str>, u32)> = findings
        .iter()
        .map(|finding| {
            (
                finding.position.rule.as_str(),
                finding.position.file.as_deref(),
                finding.position.line,
            )
        })
        .collect();
    assert!(
        rules.contains(&("expression-reference", None, 6)),
        "{rules:?}"
    );
    assert!(
        findings
            .iter()
            .all(|finding| finding.position.rule != "shellcheck"),
        "{rules:?}"
    );
}

fn report_with(diagnostics: Vec<JsonDiagnostic>, rule_defects: Vec<JsonRuleDefect>) -> JsonReport {
    JsonReport {
        column_unit: JsonColumnUnit::UnicodeScalarValues,
        complete: true,
        reasons_for_incompleteness: Vec::new(),
        diagnostics,
        rule_defects,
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
    assert_eq!(
        findings
            .iter()
            .map(|finding| finding.position.file.as_deref())
            .collect::<Vec<_>>(),
        [None, Some("actionlint.yaml")]
    );
    assert_eq!(findings[0].message, "text");
    assert_eq!(
        rust_findings_of_report(
            &identifier,
            report_with(
                Vec::new(),
                vec![JsonRuleDefect::UndeclaredCode {
                    rule: "events".to_owned(),
                    code: "undeclared".to_owned(),
                }],
            ),
        ),
        Err(RustFindingsError::RuleDefects {
            input: identifier.clone(),
            defects: 1
        })
    );
    assert_eq!(
        rust_findings_of_report(
            &identifier,
            report_with(vec![diagnostic_at(None, None)], Vec::new())
        ),
        Err(RustFindingsError::DiagnosticWithoutPosition {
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
    assert_eq!(
        project_paths(&project),
        (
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
    assert_eq!(
        project_paths(&ok),
        (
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
    assert_eq!(
        project_paths(&err),
        (Some(format!("{FIXTURES}/err").as_str()), Vec::new())
    );
    for alone in [
        recorded_input("bounded/workflow.yml", "checkout/bounded/workflow.yml"),
        recorded_input(&ok_id, "elsewhere/single.yaml"),
        recorded_input(&format!("{FIXTURES}/projects/calls"), "checkout/calls"),
    ] {
        assert_eq!(
            go_test_project(&fixture.0, &alone).unwrap(),
            GoTestProject::InputAlone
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
    for id in [
        format!("{FIXTURES}/examples/single.yaml"),
        format!("{FIXTURES}/projects/latin1/workflows/test.yaml"),
    ] {
        assert!(matches!(
            go_test_project(&fixture.0, &recorded_input(&id, &format!("checkout/{id}"))),
            Err(RecordedGoFindingsError::UnreadableFile { .. })
        ));
    }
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
    assert_eq!(
        project_paths(&project),
        (
            Some("bounded/go-codes/workflow-call/call"),
            vec![
                ".github/workflows/callee.yml",
                ".github/workflows/caller.yml"
            ]
        )
    );
    assert_eq!(
        go_test_project(
            &fixture.0,
            &recorded_input(
                "bounded/go-codes/workflow-call/alone.yml",
                "tests/fixtures/go-codes/workflow-call/alone.yml",
            ),
        )
        .unwrap(),
        GoTestProject::InputAlone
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
    )
    .unwrap();
    let positions: Vec<(&str, Option<&str>, u32)> = findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.position.file.as_deref(),
                finding.position.line,
            )
        })
        .collect();
    assert!(
        positions.contains(&("input-not-declared-by-workflow", None, 7)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&("reusable-workflow-file-not-found", None, 9)),
        "{positions:?}"
    );
    assert!(
        findings
            .iter()
            .all(|finding| finding.position.file.is_none()),
        "{positions:?}"
    );
    let alone = observe_rust_findings(
        &input("fixtures/project/workflows/test.yaml"),
        &texts,
        &GoTestProject::InputAlone,
    )
    .unwrap();
    assert!(
        alone
            .iter()
            .all(|finding| finding.position.rule != "workflow-call"),
        "{alone:?}"
    );
}
