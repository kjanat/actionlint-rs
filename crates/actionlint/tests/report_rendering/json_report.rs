use actionlint::report_rendering::JsonReport;
use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::REPORT_COLUMN_UNIT;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::json_report;
use actionlint_diagnostics::Blocking;
use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::InvalidFix;
use actionlint_diagnostics::LifecycleReport;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::UnevaluatedPlace;
use actionlint_diagnostics::UnevaluatedReason;
use actionlint_diagnostics::serialized_findings::SerializedByteSpan;
use actionlint_diagnostics::serialized_findings::SerializedColumnUnit;
use actionlint_diagnostics::serialized_findings::SerializedLocation;
use actionlint_diagnostics::serialized_findings::SerializedPosition;
use actionlint_linter::defects::PanicPayload;
use actionlint_linter::defects::RuleDefect;
use actionlint_linter::report::AnalysisReport;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::ProjectWithOneSourceFile;
use crate::SourceFileInAProject;
use crate::complete_report_of;
use crate::finding;
use crate::location_in_a_source_no_project_holds;
use crate::location_inside_the_first_character_of;
use crate::rendered_projects;
use crate::rendered_report;
use crate::retiring_runner_lifecycle;
use crate::sample_error;

fn json_of_projects(projects: &[ProjectAnalysis<'_>]) -> Value {
    serde_json::from_str(&rendered_projects(ReportFormat::Json, projects)).unwrap()
}

fn json_of_report(project: &Project, analysis: &AnalysisReport) -> Value {
    json_of_projects(&[ProjectAnalysis { project, analysis }])
}

fn json_diagnostics_of_findings(project: &Project, findings: Vec<Diagnostic>) -> Vec<Value> {
    let json = json_of_report(project, &complete_report_of(findings));
    json["diagnostics"].as_array().unwrap().clone()
}

fn property_of_each(diagnostics: &[Value], property: &str) -> Vec<Value> {
    diagnostics
        .iter()
        .map(|diagnostic| diagnostic[property].clone())
        .collect()
}

#[test]
fn the_json_report_is_one_line_with_the_fields_of_each_record_in_a_fixed_order() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let at_the_trigger = workflow.location_of("on: ", "push");
    let analysis = AnalysisReport::new(Completeness::incomplete("the plugin timed out"))
        .with_diagnostics(vec![
            sample_error(
                at_the_trigger,
                DiagnosticWording::stating("the trigger is wrong").with_help("write another"),
            )
            .with_reported_through(workflow.location_of("", "on"))
            .with_fix(
                Fix::new(
                    "Write \"pull_request\"",
                    FixApplicability::Safe,
                    vec![TextEdit {
                        location: at_the_trigger,
                        replacement: "pull_request".to_owned(),
                    }],
                )
                .unwrap(),
            )
            .with_blocking(Blocking::ReportedWithoutBlocking),
        ])
        .with_rule_defects(vec![RuleDefect::UndeclaredCode {
            rule: RuleId::new("sample-rule").unwrap(),
            code: "missing-code".to_owned(),
        }]);
    similar_asserts::assert_eq!(
        actual: rendered_report(ReportFormat::Json, &workflow.project, &analysis),
        expected: concat!(
            r#"{"column_unit":"unicode-scalar-values","complete":false,"#,
            r#""reasons_for_incompleteness":[{"kind":"reason","reason":"the plugin timed out","locations":[]}],"#,
            r#""diagnostics":[{"rule":"sample-rule","code":"sample-error","severity":"error","#,
            r#""message":"the trigger is wrong","help":"write another","#,
            r#""location":{"file":"ci.yml","byte_span":{"start":4,"end":8},"start":{"line":1,"column":5},"end":{"line":1,"column":9}},"#,
            r#""reported_through":[{"file":"ci.yml","byte_span":{"start":0,"end":2},"start":{"line":1,"column":1},"end":{"line":1,"column":3}}],"#,
            r#""fixes":[{"title":"Write \"pull_request\"","applicability":"safe","edits":[{"#,
            r#""location":{"file":"ci.yml","byte_span":{"start":4,"end":8},"start":{"line":1,"column":5},"end":{"line":1,"column":9}},"#,
            r#""replacement":"pull_request"}]}],"blocking":"reported-without-blocking"}],"#,
            r#""rule_defects":[{"kind":"undeclared-code","rule":"sample-rule","code":"missing-code"}],"#,
            r#""checked_files":0,"hidden_remote_findings":0}"#,
            "\n",
        ),
    );
}

#[test]
fn the_json_report_of_nothing_is_complete_and_empty() {
    similar_asserts::assert_eq!(
        actual: json_report(&[], 0, REPORT_COLUMN_UNIT),
        expected: JsonReport {
            column_unit: SerializedColumnUnit::UnicodeScalarValues,
            complete: true,
            reasons_for_incompleteness: Vec::new(),
            diagnostics: Vec::new(),
            rule_defects: Vec::new(),
            checked_files: 0,
            hidden_remote_findings: 0,
        },
    );
}

#[test]
fn a_json_location_states_the_bytes_of_a_span_and_both_ends_in_unicode_scalar_values() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", concat!("漢😀 = value\r\n", "last"));
    let analysis = complete_report_of(vec![
        sample_error(notes.location_of(" = ", "value"), "after two characters"),
        sample_error(notes.location_of("", "value\r\nla"), "over two lines"),
        sample_error(notes.location_of("last", ""), "empty at the end"),
        sample_error(
            location_inside_the_first_character_of(notes.file.source),
            "inside a character",
        ),
        sample_error(location_in_a_source_no_project_holds(7), "unknown source"),
    ]);
    let report = json_report(
        &[ProjectAnalysis {
            project: &notes.project,
            analysis: &analysis,
        }],
        0,
        REPORT_COLUMN_UNIT,
    );
    let position = |line, column| Some(SerializedPosition { line, column });
    let in_the_notes =
        |start, end, first: Option<SerializedPosition>, last: Option<SerializedPosition>| {
            SerializedLocation {
                file: Some("notes.txt".to_owned()),
                byte_span: SerializedByteSpan { start, end },
                start: first,
                end: last,
            }
        };
    similar_asserts::assert_eq!(
        actual: report
            .diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.location)
            .collect::<Vec<_>>(),
        expected: [
            in_the_notes(10, 15, position(1, 6), position(1, 11)),
            in_the_notes(10, 19, position(1, 6), position(2, 3)),
            in_the_notes(21, 21, position(2, 5), position(2, 5)),
            in_the_notes(1, 2, None, None),
            SerializedLocation {
                file: None,
                byte_span: SerializedByteSpan { start: 0, end: 1 },
                start: None,
                end: None,
            },
        ],
    );
}

#[test]
fn a_json_diagnostic_names_its_severity_in_lower_case_and_has_a_help_field_for_a_help_text() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let at_the_trigger = workflow.location_of("on: ", "push");
    let diagnostics = json_diagnostics_of_findings(
        &workflow.project,
        vec![
            finding(
                Severity::Error,
                "sample-error",
                at_the_trigger,
                DiagnosticWording::stating("the condition is always true").with_help("remove it"),
            ),
            finding(
                Severity::Warning,
                "sample-warning",
                at_the_trigger,
                "a warning",
            ),
            finding(
                Severity::Information,
                "sample-information",
                at_the_trigger,
                "a note",
            ),
        ],
    );
    similar_asserts::assert_eq!(
        actual: diagnostics
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic["severity"].clone(),
                    diagnostic["message"].clone(),
                    diagnostic.get("help").cloned(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [
            (
                json!("error"),
                json!("the condition is always true"),
                Some(json!("remove it")),
            ),
            (json!("warning"), json!("a warning"), None),
            (json!("information"), json!("a note"), None),
        ],
    );
}

#[test]
fn a_json_diagnostic_carries_each_fix_with_its_applicability_and_the_place_of_each_edit() {
    let mut builder = ProjectBuilder::new();
    let workflow = SourceFileInAProject::added_to(&mut builder, "ci.yml", "on: push\n");
    let manifest = SourceFileInAProject::added_to(&mut builder, "action.yml", "name: old\n");
    let project = builder.build();
    let at_the_trigger = workflow.location_of("on: ", "push");
    let diagnostics = json_diagnostics_of_findings(
        &project,
        vec![
            sample_error(at_the_trigger, "the trigger is wrong")
                .with_fix(
                    Fix::new(
                        "Write \"pull_request\"",
                        FixApplicability::Safe,
                        vec![TextEdit {
                            location: at_the_trigger,
                            replacement: "pull_request".to_owned(),
                        }],
                    )
                    .unwrap(),
                )
                .with_fix(
                    Fix::new(
                        "Rename the action",
                        FixApplicability::NeedsReview,
                        vec![
                            TextEdit {
                                location: manifest.location_of("name: ", "old"),
                                replacement: "new".to_owned(),
                            },
                            TextEdit {
                                location: location_in_a_source_no_project_holds(7),
                                replacement: String::new(),
                            },
                        ],
                    )
                    .unwrap(),
                ),
            sample_error(at_the_trigger, "without a fix"),
        ],
    );
    similar_asserts::assert_eq!(
        actual: property_of_each(&diagnostics, "fixes"),
        expected: [
            json!([
                {
                    "title": "Write \"pull_request\"",
                    "applicability": "safe",
                    "edits": [{
                        "location": {
                            "file": "ci.yml",
                            "byte_span": { "start": 4, "end": 8 },
                            "start": { "line": 1, "column": 5 },
                            "end": { "line": 1, "column": 9 },
                        },
                        "replacement": "pull_request",
                    }],
                },
                {
                    "title": "Rename the action",
                    "applicability": "needs-review",
                    "edits": [
                        {
                            "location": {
                                "file": "action.yml",
                                "byte_span": { "start": 6, "end": 9 },
                                "start": { "line": 1, "column": 7 },
                                "end": { "line": 1, "column": 10 },
                            },
                            "replacement": "new",
                        },
                        {
                            "location": {
                                "file": null,
                                "byte_span": { "start": 0, "end": 1 },
                                "start": null,
                                "end": null,
                            },
                            "replacement": "",
                        },
                    ],
                },
            ]),
            json!([]),
        ],
    );
}

#[test]
fn a_json_diagnostic_lists_each_place_it_was_reported_through() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    let diagnostics = json_diagnostics_of_findings(
        &workflow.project,
        vec![
            sample_error(
                workflow.location_of("name: ", "ci"),
                "reported through two places",
            )
            .with_reported_through(workflow.location_of("on: ", "push"))
            .with_reported_through(location_in_a_source_no_project_holds(7)),
            sample_error(workflow.location_of("name: ", "ci"), "reported directly"),
        ],
    );
    similar_asserts::assert_eq!(
        actual: property_of_each(&diagnostics, "reported_through"),
        expected: [
            json!([
                {
                    "file": "ci.yml",
                    "byte_span": { "start": 4, "end": 8 },
                    "start": { "line": 1, "column": 5 },
                    "end": { "line": 1, "column": 9 },
                },
                {
                    "file": null,
                    "byte_span": { "start": 0, "end": 1 },
                    "start": null,
                    "end": null,
                },
            ]),
            json!([]),
        ],
    );
}

#[test]
fn a_json_diagnostic_has_a_blocking_field_when_it_is_reported_without_blocking() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let at_the_trigger = workflow.location_of("on: ", "push");
    let diagnostics = json_diagnostics_of_findings(
        &workflow.project,
        vec![
            finding(
                Severity::Error,
                "blocking-error",
                at_the_trigger,
                "it blocks",
            ),
            finding(
                Severity::Error,
                "dependency-error",
                at_the_trigger,
                "it is reported",
            )
            .with_blocking(Blocking::ReportedWithoutBlocking),
            finding(
                Severity::Warning,
                "dependency-warning",
                at_the_trigger,
                "it is reported",
            )
            .with_blocking(Blocking::ReportedWithoutBlocking),
        ],
    );
    similar_asserts::assert_eq!(
        actual: diagnostics
            .iter()
            .map(|diagnostic| (diagnostic["code"].clone(), diagnostic.get("blocking").cloned()))
            .collect::<Vec<_>>(),
        expected: [
            (json!("blocking-error"), None),
            (
                json!("dependency-error"),
                Some(json!("reported-without-blocking")),
            ),
            (
                json!("dependency-warning"),
                Some(json!("reported-without-blocking")),
            ),
        ],
    );
}

#[test]
fn the_json_report_names_each_rule_defect_by_kind() {
    let project = ProjectBuilder::new().build();
    let analysis = AnalysisReport::new(Completeness::complete()).with_rule_defects(vec![
        RuleDefect::UndeclaredCode {
            rule: RuleId::new("sample-rule").unwrap(),
            code: "missing-code".to_owned(),
        },
        RuleDefect::InvalidFix {
            rule: RuleId::new("other-rule").unwrap(),
            defect: InvalidFix::NoEdits,
        },
        RuleDefect::Panicked {
            rule: RuleId::new("loud-rule").unwrap(),
            payload: PanicPayload::Text("index out of bounds".to_owned()),
        },
        RuleDefect::Panicked {
            rule: RuleId::new("quiet-rule").unwrap(),
            payload: PanicPayload::NotText,
        },
    ]);
    let json = json_of_report(&project, &analysis);
    similar_asserts::assert_eq!(
        actual: (&json["complete"], &json["rule_defects"]),
        expected: (
            &json!(true),
            &json!([
                { "kind": "undeclared-code", "rule": "sample-rule", "code": "missing-code" },
                {
                    "kind": "invalid-fix",
                    "rule": "other-rule",
                    "defect": InvalidFix::NoEdits.to_string(),
                },
                { "kind": "panicked", "rule": "loud-rule", "message": "index out of bounds" },
                { "kind": "panicked", "rule": "quiet-rule", "message": null },
            ]),
        ),
    );
}

#[test]
fn the_json_report_is_incomplete_with_a_reason_and_with_unevaluated_rules_for_one_reason() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            steps:
              - run: a
              - run: b
        "#},
    );
    let reason_the_rules_were_skipped = UnevaluatedReason {
        explanation: "cannot check the run scripts under shell \"pwsh\"",
        document: "ci.yml",
    };
    let skipped = |rule: &str, text_under_the_span: &str| UnevaluatedPlace {
        rule: RuleId::new(rule).unwrap(),
        explanation: reason_the_rules_were_skipped.explanation.to_owned(),
        document: reason_the_rules_were_skipped.document.to_owned(),
        location: workflow.location_of("", text_under_the_span),
    };
    let analysis = AnalysisReport::new(
        Completeness::incomplete_at(
            "the action could not be fetched",
            workflow.location_of("", "steps"),
        )
        .with_unevaluated_place(skipped("shellcheck", "run: a"))
        .with_unevaluated_place(skipped("invalid-output-file", "run: a"))
        .with_unevaluated_place(skipped("shellcheck", "run: b")),
    );
    let json = json_of_report(&workflow.project, &analysis);
    similar_asserts::assert_eq!(
        actual: (&json["complete"], &json["reasons_for_incompleteness"]),
        expected: (
            &json!(false),
            &json!([
                {
                    "kind": "reason",
                    "reason": "the action could not be fetched",
                    "locations": [{
                        "file": "ci.yml",
                        "byte_span": { "start": 0, "end": 5 },
                        "start": { "line": 1, "column": 1 },
                        "end": { "line": 1, "column": 6 },
                    }],
                },
                {
                    "kind": "unevaluated",
                    "rules": ["invalid-output-file", "shellcheck"],
                    "reason": reason_the_rules_were_skipped.to_string(),
                    "locations": [
                        {
                            "file": "ci.yml",
                            "byte_span": { "start": 11, "end": 17 },
                            "start": { "line": 2, "column": 5 },
                            "end": { "line": 2, "column": 11 },
                        },
                        {
                            "file": "ci.yml",
                            "byte_span": { "start": 22, "end": 28 },
                            "start": { "line": 3, "column": 5 },
                            "end": { "line": 3, "column": 11 },
                        },
                    ],
                },
            ]),
        ),
    );
}

#[test]
fn the_json_report_joins_the_findings_notes_and_rule_defects_of_all_projects() {
    let first = ProjectWithOneSourceFile::named("first.yml", "on: push\n");
    let second = ProjectWithOneSourceFile::named("second.yml", "on: pull_request\n");
    let first_analysis =
        AnalysisReport::new(Completeness::incomplete("the first plugin timed out"))
            .with_diagnostics(vec![sample_error(
                first.location_of("", "on"),
                "in the first project",
            )])
            .with_rule_defects(vec![RuleDefect::UndeclaredCode {
                rule: RuleId::new("first-rule").unwrap(),
                code: "missing-code".to_owned(),
            }]);
    let second_analysis =
        AnalysisReport::new(Completeness::incomplete("the second plugin timed out"))
            .with_diagnostics(vec![sample_error(
                second.location_of("", "on"),
                "in the second project",
            )])
            .with_rule_defects(vec![RuleDefect::UndeclaredCode {
                rule: RuleId::new("second-rule").unwrap(),
                code: "missing-code".to_owned(),
            }]);
    let json = json_of_projects(&[
        ProjectAnalysis {
            project: &first.project,
            analysis: &first_analysis,
        },
        ProjectAnalysis {
            project: &second.project,
            analysis: &second_analysis,
        },
    ]);
    let property_of_each_record = |list: &str, property: &str| -> Vec<Value> {
        json[list]
            .as_array()
            .unwrap()
            .iter()
            .map(|record| record[property].clone())
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: (
            property_of_each_record("diagnostics", "message"),
            property_of_each_record("reasons_for_incompleteness", "reason"),
            property_of_each_record("rule_defects", "rule"),
        ),
        expected: (
            vec![json!("in the first project"), json!("in the second project")],
            vec![
                json!("the first plugin timed out"),
                json!("the second plugin timed out"),
            ],
            vec![json!("first-rule"), json!("second-rule")],
        ),
    );
}

/// The keys follow `TestLifecycleOutput` and `TestLifecycleOptionalDatesAreOmitted` of the Go
/// implementation.
///
/// - [`lifecycle_test.go`, lines 16 to 129][go-json]
///
/// [go-json]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/output/lifecycle_test.go#L16-L129
#[test]
fn a_finding_with_a_lifecycle_report_carries_it_and_leaves_out_missing_dates() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "runs-on: ubuntu-22.04\n");
    let at_the_runner = workflow.location_of("runs-on: ", "ubuntu-22.04");
    let without_dates = LifecycleReport {
        announced_on: None,
        effective_on: None,
        policies: Vec::new(),
        ..retiring_runner_lifecycle()
    };
    let diagnostics = json_diagnostics_of_findings(
        &workflow.project,
        vec![
            sample_error(at_the_runner, "the runner is retiring")
                .with_lifecycle(retiring_runner_lifecycle()),
            sample_error(at_the_runner, "the runner is unknown").with_lifecycle(without_dates),
            sample_error(at_the_runner, "the label is odd"),
        ],
    );
    similar_asserts::assert_eq!(
        actual: property_of_each(&diagnostics, "lifecycle"),
        expected: vec![
            json!({
                "subject": "runners",
                "name": "ubuntu-22.04",
                "event": "support-ends",
                "source": "https://example.com/notice",
                "announced_on": "2026-01-01",
                "effective_on": "2026-12-01",
                "as_of": "2026-11-15",
                "policies": [
                    {
                        "id": "retirement-warning",
                        "description": "Warn before retirement",
                        "origin": "project",
                        "severity": "warning",
                        "starts_on": "2026-09-01",
                        "enforced": false
                    },
                    {
                        "id": "retirement-required",
                        "description": "Require migration",
                        "origin": "organization",
                        "severity": "error",
                        "starts_on": "2026-11-01",
                        "enforced": true
                    }
                ]
            }),
            json!({
                "subject": "runners",
                "name": "ubuntu-22.04",
                "event": "support-ends",
                "source": "https://example.com/notice",
                "as_of": "2026-11-15",
                "policies": []
            }),
            Value::Null,
        ],
    );
}
