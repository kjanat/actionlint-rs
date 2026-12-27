use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::InvalidFix;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::UnevaluatedPlace;
use actionlint_diagnostics::UnevaluatedReason;
use actionlint_linter::defects::PanicPayload;
use actionlint_linter::defects::RuleDefect;
use actionlint_linter::report::CheckReport;
use actionlint_linter::report::Finding;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::ProjectWithOneSourceFile;
use crate::complete_report_of;
use crate::rendered_projects;
use crate::rendered_report;
use crate::sample_error;

fn json_lines_records_of_projects(projects: &[ProjectAnalysis<'_>]) -> Vec<Value> {
    rendered_projects(ReportFormat::JsonLines, projects)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn json_lines_records_of_report(project: &Project, analysis: &CheckReport) -> Vec<Value> {
    json_lines_records_of_projects(&[ProjectAnalysis { project, analysis }])
}

#[test]
fn json_lines_print_one_line_per_finding_and_summary_in_fixed_field_order() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let at_the_trigger = workflow.location_of("on: ", "push");
    let analysis = CheckReport::new(Completeness::incomplete("the plugin timed out"))
        .with_diagnostics(vec![
            Finding::unresolved_dependency(
                sample_error(
                    at_the_trigger,
                    DiagnosticWording::stating("the trigger is wrong").with_help("write another"),
                )
                .with_reported_through(workflow.location_of("", "on"))
                .with_fix(
                    Fix::new(
                        "Write \"pull_request\"",
                        FixApplicability::NeedsReview,
                        vec![TextEdit {
                            location: at_the_trigger,
                            replacement: "pull_request".to_owned(),
                        }],
                    )
                    .unwrap(),
                ),
            ),
            Finding::project(sample_error(
                workflow.location_of("", "on"),
                "the key is odd",
            )),
        ])
        .with_rule_defects(vec![RuleDefect::UndeclaredCode {
            rule: RuleId::new("sample-rule").unwrap(),
            code: "missing-code".to_owned(),
        }]);
    similar_asserts::assert_eq!(
        actual: rendered_report(ReportFormat::JsonLines, &workflow.project, &analysis),
        expected: concat!(
            r#"{"type":"diagnostic","rule":"sample-rule","code":"sample-error","severity":"error","#,
            r#""message":"the trigger is wrong","help":"write another","#,
            r#""location":{"file":"ci.yml","byte_span":{"start":4,"end":8},"start":{"line":1,"column":5},"end":{"line":1,"column":9}},"#,
            r#""reported_through":[{"file":"ci.yml","byte_span":{"start":0,"end":2},"start":{"line":1,"column":1},"end":{"line":1,"column":3}}],"#,
            r#""fixes":[{"title":"Write \"pull_request\"","applicability":"needs-review","edits":[{"#,
            r#""location":{"file":"ci.yml","byte_span":{"start":4,"end":8},"start":{"line":1,"column":5},"end":{"line":1,"column":9}},"#,
            r#""replacement":"pull_request"}]}],"blocking":"reported-without-blocking"}"#,
            "\n",
            r#"{"type":"diagnostic","rule":"sample-rule","code":"sample-error","severity":"error","#,
            r#""message":"the key is odd","#,
            r#""location":{"file":"ci.yml","byte_span":{"start":0,"end":2},"start":{"line":1,"column":1},"end":{"line":1,"column":3}},"#,
            r#""reported_through":[],"fixes":[]}"#,
            "\n",
            r#"{"type":"summary","column_unit":"unicode-scalar-values","complete":false,"#,
            r#""reasons_for_incompleteness":[{"kind":"reason","reason":"the plugin timed out","locations":[]}],"#,
            r#""rule_defects":[{"kind":"undeclared-code","rule":"sample-rule","code":"missing-code"}],"#,
            r#""checked_files":0,"hidden_remote_findings":0}"#,
            "\n",
        ),
    );
}

#[test]
fn json_lines_of_no_findings_are_one_summary_record() {
    let project = ProjectBuilder::new().build();
    let analysis = CheckReport::new(Completeness::complete());
    let summary_of_nothing = json!({
        "type": "summary",
        "column_unit": "unicode-scalar-values",
        "complete": true,
        "reasons_for_incompleteness": [],
        "rule_defects": [],
        "checked_files": 0,
        "hidden_remote_findings": 0,
    });
    similar_asserts::assert_eq!(
        actual: [
            json_lines_records_of_projects(&[]),
            json_lines_records_of_report(&project, &analysis),
        ],
        expected: [
            vec![summary_of_nothing.clone()],
            vec![summary_of_nothing],
        ],
    );
}

#[test]
fn json_lines_summary_names_each_rule_defect_and_incompleteness_note() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            steps:
              - run: a
        "#},
    );
    let reason_the_rule_was_skipped = UnevaluatedReason {
        explanation: "cannot check the run scripts under shell \"pwsh\"",
        document: "ci.yml",
    };
    let analysis = CheckReport::new(
        Completeness::incomplete("the plugin timed out").with_unevaluated_place(UnevaluatedPlace {
            rule: RuleId::new("shellcheck").unwrap(),
            explanation: reason_the_rule_was_skipped.explanation.to_owned(),
            document: reason_the_rule_was_skipped.document.to_owned(),
            location: workflow.location_of("", "run: a"),
        }),
    )
    .with_rule_defects(vec![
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
    similar_asserts::assert_eq!(
        actual: json_lines_records_of_report(&workflow.project, &analysis),
        expected: [json!({
            "type": "summary",
            "column_unit": "unicode-scalar-values",
            "complete": false,
            "reasons_for_incompleteness": [
                { "kind": "reason", "reason": "the plugin timed out", "locations": [] },
                {
                    "kind": "unevaluated",
                    "rules": ["shellcheck"],
                    "reason": reason_the_rule_was_skipped.to_string(),
                    "locations": [{
                        "file": "ci.yml",
                        "byte_span": { "start": 11, "end": 17 },
                        "start": { "line": 2, "column": 5 },
                        "end": { "line": 2, "column": 11 },
                    }],
                },
            ],
            "rule_defects": [
                { "kind": "undeclared-code", "rule": "sample-rule", "code": "missing-code" },
                {
                    "kind": "invalid-fix",
                    "rule": "other-rule",
                    "defect": InvalidFix::NoEdits.to_string(),
                },
                { "kind": "panicked", "rule": "loud-rule", "message": "index out of bounds" },
                { "kind": "panicked", "rule": "quiet-rule", "message": null },
            ],
            "checked_files": 0,
            "hidden_remote_findings": 0,
        })],
    );
}

#[test]
fn json_lines_list_findings_in_project_order() {
    let first = ProjectWithOneSourceFile::named("first.yml", "on: push\n");
    let second = ProjectWithOneSourceFile::named("second.yml", "on: pull_request\n");
    let first_analysis = complete_report_of(vec![sample_error(
        first.location_of("", "on"),
        "in the first project",
    )]);
    let second_analysis = complete_report_of(vec![sample_error(
        second.location_of("", "on"),
        "in the second project",
    )]);
    let records = json_lines_records_of_projects(&[
        ProjectAnalysis {
            project: &first.project,
            analysis: &first_analysis,
        },
        ProjectAnalysis {
            project: &second.project,
            analysis: &second_analysis,
        },
    ]);
    similar_asserts::assert_eq!(
        actual: records
            .iter()
            .map(|record| (record["type"].clone(), record["location"]["file"].clone()))
            .collect::<Vec<_>>(),
        expected: [
            (json!("diagnostic"), json!("first.yml")),
            (json!("diagnostic"), json!("second.yml")),
            (json!("summary"), Value::Null),
        ],
    );
}
