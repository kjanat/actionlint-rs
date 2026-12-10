use actionlint_analysis_engine::AnalysisReport;
use actionlint_diagnostic::{
    Blocking, Completeness, Diagnostic, DiagnosticWording, Fix, FixApplicability, InvalidFix,
    RuleId, Severity, SkippedRuleNote, SkippedRuleReason, TextEdit,
};
use actionlint_project_model::{Project, ProjectBuilder};
use actionlint_report_rendering::{
    JsonByteSpan, JsonColumnUnit, JsonLocation, JsonPosition, JsonReport, ProjectAnalysis,
    ReportFormat, json_report,
};
use actionlint_rule_api::RuleDefect;
use indoc::indoc;
use serde_json::{Value, json};

use crate::{
    ProjectWithOneSourceFile, SourceFileInAProject, complete_report_of, finding,
    location_in_a_source_no_project_holds, location_inside_the_first_character_of,
    rendered_projects, rendered_report, sample_error,
};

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
    let analysis = AnalysisReport {
        diagnostics: vec![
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
        ],
        completeness: Completeness::incomplete("the plugin timed out"),
        rule_defects: vec![RuleDefect::UndeclaredCode {
            rule: RuleId::new("sample-rule").unwrap(),
            code: "missing-code".to_owned(),
        }],
    };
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
        actual: json_report(&[], 0),
        expected: JsonReport {
            column_unit: JsonColumnUnit::UnicodeScalarValues,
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
    );
    let position = |line, column| Some(JsonPosition { line, column });
    let in_the_notes =
        |start, end, first: Option<JsonPosition>, last: Option<JsonPosition>| JsonLocation {
            file: Some("notes.txt".to_owned()),
            byte_span: JsonByteSpan { start, end },
            start: first,
            end: last,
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
            JsonLocation {
                file: None,
                byte_span: JsonByteSpan { start: 0, end: 1 },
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
    let analysis = AnalysisReport {
        diagnostics: Vec::new(),
        completeness: Completeness::complete(),
        rule_defects: vec![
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
                message: Some("index out of bounds".to_owned()),
            },
            RuleDefect::Panicked {
                rule: RuleId::new("quiet-rule").unwrap(),
                message: None,
            },
        ],
    };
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
fn the_json_report_is_incomplete_with_a_reason_and_with_rules_skipped_for_one_reason() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            steps:
              - run: a
              - run: b
        "#},
    );
    let reason_the_rules_were_skipped = SkippedRuleReason {
        explanation: "cannot check the run scripts under shell \"pwsh\"",
        document: "ci.yml",
    };
    let skipped = |rule: &str, text_under_the_span: &str| SkippedRuleNote {
        rule: RuleId::new(rule).unwrap(),
        explanation: reason_the_rules_were_skipped.explanation.to_owned(),
        document: reason_the_rules_were_skipped.document.to_owned(),
        location: workflow.location_of("", text_under_the_span),
    };
    let analysis = AnalysisReport {
        diagnostics: Vec::new(),
        completeness: Completeness::incomplete_at(
            "the action could not be fetched",
            workflow.location_of("", "steps"),
        )
        .with_skipped_rule_note(skipped("shellcheck", "run: a"))
        .with_skipped_rule_note(skipped("invalid-output-file", "run: a"))
        .with_skipped_rule_note(skipped("shellcheck", "run: b")),
        rule_defects: Vec::new(),
    };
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
                    "kind": "rules-skipped",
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
    let first_analysis = AnalysisReport {
        diagnostics: vec![sample_error(
            first.location_of("", "on"),
            "in the first project",
        )],
        completeness: Completeness::incomplete("the first plugin timed out"),
        rule_defects: vec![RuleDefect::UndeclaredCode {
            rule: RuleId::new("first-rule").unwrap(),
            code: "missing-code".to_owned(),
        }],
    };
    let second_analysis = AnalysisReport {
        diagnostics: vec![sample_error(
            second.location_of("", "on"),
            "in the second project",
        )],
        completeness: Completeness::incomplete("the second plugin timed out"),
        rule_defects: vec![RuleDefect::UndeclaredCode {
            rule: RuleId::new("second-rule").unwrap(),
            code: "missing-code".to_owned(),
        }],
    };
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
