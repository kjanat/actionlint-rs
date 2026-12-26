use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint_diagnostic::Blocking;
use actionlint_diagnostic::Completeness;
use actionlint_diagnostic::Diagnostic;
use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Fix;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::InvalidFix;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::TextEdit;
use actionlint_diagnostic::UnevaluatedPlace;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::rule_defects::PanicPayload;
use actionlint_rule_analysis::rule_defects::RuleDefect;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::ProjectWithOneSourceFile;
use crate::SourceFileInAProject;
use crate::complete_report_of;
use crate::finding;
use crate::finding_of_rule;
use crate::location_in_a_source_no_project_holds;
use crate::location_inside_the_first_character_of;
use crate::rendered_projects;
use crate::retiring_runner_lifecycle;
use crate::sample_error;

fn sarif_of_projects(projects: &[ProjectAnalysis<'_>]) -> Value {
    serde_json::from_str(&rendered_projects(ReportFormat::Sarif, projects)).unwrap()
}

fn sarif_of_report(project: &Project, analysis: &AnalysisReport) -> Value {
    sarif_of_projects(&[ProjectAnalysis { project, analysis }])
}

fn sarif_results_of_findings(project: &Project, findings: Vec<Diagnostic>) -> Vec<Value> {
    let sarif = sarif_of_report(project, &complete_report_of(findings));
    sarif["runs"][0]["results"].as_array().unwrap().clone()
}

fn property_of_each(results: &[Value], property: &str) -> Vec<Value> {
    results
        .iter()
        .map(|result| result[property].clone())
        .collect()
}

fn region(start_line: u32, start_column: u32, end_line: u32, end_column: u32) -> Value {
    json!({
        "startLine": start_line,
        "startColumn": start_column,
        "endLine": end_line,
        "endColumn": end_column,
    })
}

fn safe_fix(title: &str, edits: Vec<TextEdit>) -> Fix {
    Fix::new(title, FixApplicability::Safe, edits).unwrap()
}

#[test]
fn a_sarif_report_follows_version_2_1_0() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    let at_the_trigger = workflow.location_of("on: ", "push");
    let analysis = AnalysisReport::new(Completeness::incomplete("the plugin timed out"))
        .with_diagnostics(vec![
            sample_error(
                at_the_trigger,
                indoc! {r#"
                    the trigger is wrong:
                    second line"#},
            )
            .with_reported_through(workflow.location_of("", "name"))
            .with_fix(safe_fix(
                "Write \"pull_request\"",
                vec![TextEdit {
                    location: at_the_trigger,
                    replacement: "pull_request".to_owned(),
                }],
            )),
            finding_of_rule(
                "other-rule",
                Severity::Warning,
                "other-warning",
                workflow.location_of("name: ", "ci"),
                "the name is short",
            ),
            finding(
                Severity::Information,
                "sample-information",
                location_in_a_source_no_project_holds(7),
                "unknown source",
            ),
        ]);
    similar_asserts::assert_eq!(
        actual: sarif_of_report(&workflow.project, &analysis),
        expected: serde_json::from_str::<Value>(include_str!(
            "fixtures/sarif_report_of_three_findings.sarif.json"
        ))
        .unwrap(),
    );
}

#[test]
fn a_sarif_report_of_no_findings_is_one_line_with_one_run_and_no_results() {
    let expected = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": { "name": "actionlint", "version": "9.8.7", "rules": [] } },
            "columnKind": "unicodeCodePoints",
            "invocations": [{ "executionSuccessful": true, "toolExecutionNotifications": [] }],
            "results": [],
        }],
    });
    let project = ProjectBuilder::new().build();
    let analysis = complete_report_of(Vec::new());
    similar_asserts::assert_eq!(
        actual: [
            sarif_of_projects(&[]),
            sarif_of_report(&project, &analysis),
        ],
        expected: [expected.clone(), expected.clone()],
    );
    similar_asserts::assert_eq!(
        actual: rendered_projects(ReportFormat::Sarif, &[]),
        expected: format!("{expected}\n"),
    );
}

#[test]
fn a_sarif_region_names_both_ends_of_a_span_in_unicode_scalar_values() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", concat!("漢😀 = value\r\n", "last"));
    let results = sarif_results_of_findings(
        &notes.project,
        vec![
            sample_error(notes.location_of(" = ", "value"), "after two characters"),
            sample_error(notes.location_of("", "value\r\nla"), "over two lines"),
            sample_error(notes.location_of("last", ""), "empty at the end"),
        ],
    );
    let located_in_the_notes = |region: Value| {
        json!([{
            "physicalLocation": {
                "artifactLocation": { "uri": "notes.txt" },
                "region": region,
            },
        }])
    };
    similar_asserts::assert_eq!(
        actual: property_of_each(&results, "locations"),
        expected: [
            located_in_the_notes(region(1, 6, 1, 11)),
            located_in_the_notes(region(1, 6, 2, 3)),
            located_in_the_notes(region(2, 5, 2, 5)),
        ],
    );
}

#[test]
fn a_sarif_location_has_no_region_for_a_span_that_splits_a_character_and_is_absent_for_an_unknown_source()
 {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "漢字\n");
    let results = sarif_results_of_findings(
        &notes.project,
        vec![
            sample_error(
                location_inside_the_first_character_of(notes.file.source),
                "inside a character",
            ),
            sample_error(location_in_a_source_no_project_holds(7), "unknown source"),
        ],
    );
    similar_asserts::assert_eq!(
        actual: property_of_each(&results, "locations"),
        expected: [
            json!([{ "physicalLocation": { "artifactLocation": { "uri": "notes.txt" } } }]),
            json!([]),
        ],
    );
}

#[test]
fn sarif_related_locations_are_the_places_in_known_files_a_finding_was_reported_through() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    let results = sarif_results_of_findings(
        &workflow.project,
        vec![
            sample_error(
                workflow.location_of("name: ", "ci"),
                "reported through two places",
            )
            .with_reported_through(location_in_a_source_no_project_holds(7))
            .with_reported_through(workflow.location_of("on: ", "push")),
            sample_error(workflow.location_of("name: ", "ci"), "reported directly"),
        ],
    );
    similar_asserts::assert_eq!(
        actual: property_of_each(&results, "relatedLocations"),
        expected: [
            json!([{
                "physicalLocation": {
                    "artifactLocation": { "uri": "ci.yml" },
                    "region": region(1, 5, 1, 9),
                },
            }]),
            Value::Null,
        ],
    );
}

#[test]
fn a_sarif_fix_groups_its_edits_by_file() {
    let mut builder = ProjectBuilder::new();
    let workflow = SourceFileInAProject::added_to(
        &mut builder,
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    let manifest = SourceFileInAProject::added_to(&mut builder, "action.yml", "name: old\n");
    let project = builder.build();
    let results = sarif_results_of_findings(
        &project,
        vec![
            sample_error(workflow.location_of("name: ", "ci"), "the names differ").with_fix(
                safe_fix(
                    "Rename both",
                    vec![
                        TextEdit {
                            location: workflow.location_of("name: ", "ci"),
                            replacement: "new".to_owned(),
                        },
                        TextEdit {
                            location: manifest.location_of("name: ", "old"),
                            replacement: "new".to_owned(),
                        },
                        TextEdit {
                            location: workflow.location_of("on: ", "push"),
                            replacement: "pull_request".to_owned(),
                        },
                    ],
                ),
            ),
        ],
    );
    similar_asserts::assert_eq!(
        actual: property_of_each(&results, "fixes"),
        expected: [json!([{
            "description": { "text": "Rename both" },
            "artifactChanges": [
                {
                    "artifactLocation": { "uri": "ci.yml" },
                    "replacements": [
                        {
                            "deletedRegion": region(1, 5, 1, 9),
                            "insertedContent": { "text": "pull_request" },
                        },
                        {
                            "deletedRegion": region(2, 7, 2, 9),
                            "insertedContent": { "text": "new" },
                        },
                    ],
                },
                {
                    "artifactLocation": { "uri": "action.yml" },
                    "replacements": [{
                        "deletedRegion": region(1, 7, 1, 10),
                        "insertedContent": { "text": "new" },
                    }],
                },
            ],
        }])],
    );
}

#[test]
fn a_sarif_result_leaves_out_a_fix_with_an_edit_it_cannot_place() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "漢字 = value\n");
    let at_the_value = notes.location_of(" = ", "value");
    let edit_of_the_value = || TextEdit {
        location: at_the_value,
        replacement: "other".to_owned(),
    };
    let fix_with_an_edit_in_an_unknown_source = safe_fix(
        "Edit an unknown source",
        vec![
            edit_of_the_value(),
            TextEdit {
                location: location_in_a_source_no_project_holds(7),
                replacement: "other".to_owned(),
            },
        ],
    );
    let fix_with_an_edit_inside_a_character = safe_fix(
        "Edit inside a character",
        vec![
            TextEdit {
                location: location_inside_the_first_character_of(notes.file.source),
                replacement: "other".to_owned(),
            },
            edit_of_the_value(),
        ],
    );
    let results = sarif_results_of_findings(
        &notes.project,
        vec![
            sample_error(at_the_value, "one fix of three has a place")
                .with_fix(fix_with_an_edit_in_an_unknown_source.clone())
                .with_fix(safe_fix("Write the other value", vec![edit_of_the_value()]))
                .with_fix(fix_with_an_edit_inside_a_character),
            sample_error(at_the_value, "no fix has a place")
                .with_fix(fix_with_an_edit_in_an_unknown_source),
        ],
    );
    similar_asserts::assert_eq!(
        actual: property_of_each(&results, "fixes"),
        expected: [
            json!([{
                "description": { "text": "Write the other value" },
                "artifactChanges": [{
                    "artifactLocation": { "uri": "notes.txt" },
                    "replacements": [{
                        "deletedRegion": region(1, 6, 1, 11),
                        "insertedContent": { "text": "other" },
                    }],
                }],
            }]),
            Value::Null,
        ],
    );
}

#[test]
fn a_sarif_rule_index_points_into_the_sorted_rules_of_all_projects() {
    let first = ProjectWithOneSourceFile::named("first.yml", "on: push\n");
    let second = ProjectWithOneSourceFile::named("second.yml", "on: pull_request\n");
    let first_analysis = complete_report_of(vec![finding_of_rule(
        "middle-rule",
        Severity::Error,
        "sample-error",
        first.location_of("", "on"),
        "in the first project",
    )]);
    let second_analysis = complete_report_of(vec![
        finding_of_rule(
            "last-rule",
            Severity::Error,
            "sample-error",
            second.location_of("", "on"),
            "in the second project",
        ),
        finding_of_rule(
            "early-rule",
            Severity::Error,
            "sample-error",
            second.location_of("", "on"),
            "in the second project",
        ),
        finding_of_rule(
            "middle-rule",
            Severity::Error,
            "sample-error",
            second.location_of("", "on"),
            "in the second project",
        ),
    ]);
    let sarif = sarif_of_projects(&[
        ProjectAnalysis {
            project: &first.project,
            analysis: &first_analysis,
        },
        ProjectAnalysis {
            project: &second.project,
            analysis: &second_analysis,
        },
    ]);
    let run = &sarif["runs"][0];
    let rule_id_and_index: Vec<(Value, Value)> = run["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| (result["ruleId"].clone(), result["ruleIndex"].clone()))
        .collect();
    similar_asserts::assert_eq!(
        actual: (run["tool"]["driver"]["rules"].clone(), rule_id_and_index),
        expected: (
            json!([{ "id": "early-rule" }, { "id": "last-rule" }, { "id": "middle-rule" }]),
            vec![
                (json!("middle-rule"), json!(2)),
                (json!("last-rule"), json!(1)),
                (json!("early-rule"), json!(0)),
                (json!("middle-rule"), json!(2)),
            ],
        ),
    );
}

#[test]
fn a_sarif_result_adds_the_help_text_as_a_paragraph_of_its_message_and_as_a_property() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let results = sarif_results_of_findings(
        &workflow.project,
        vec![sample_error(
            workflow.location_of("on: ", "push"),
            DiagnosticWording::stating("the condition is always true").with_help("remove it"),
        )],
    );
    similar_asserts::assert_eq!(
        actual: (
            results[0]["message"]["text"].as_str(),
            &results[0]["properties"],
        ),
        expected: (
            Some(indoc! {r#"
                the condition is always true

                help: remove it"#}),
            &json!({ "code": "sample-error", "help": "remove it" }),
        ),
    );
}

#[test]
fn sarif_keeps_the_level_and_marks_blocking_in_the_property_bag() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let at_the_trigger = workflow.location_of("on: ", "push");
    let results = sarif_results_of_findings(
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
            finding(
                Severity::Information,
                "dependency-information",
                at_the_trigger,
                "it is reported",
            )
            .with_blocking(Blocking::ReportedWithoutBlocking),
        ],
    );
    similar_asserts::assert_eq!(
        actual: results
            .iter()
            .map(|result| (result["level"].clone(), result["properties"].clone()))
            .collect::<Vec<_>>(),
        expected: [
            (json!("error"), json!({ "code": "blocking-error" })),
            (
                json!("error"),
                json!({ "code": "dependency-error", "blocking": "reported-without-blocking" }),
            ),
            (
                json!("warning"),
                json!({ "code": "dependency-warning", "blocking": "reported-without-blocking" }),
            ),
            (
                json!("note"),
                json!({ "code": "dependency-information", "blocking": "reported-without-blocking" }),
            ),
        ],
    );
}

#[test]
fn each_note_about_incompleteness_is_a_sarif_notification_with_its_places_and_skipped_rules() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            steps:
              - run: a
              - run: b
        "#},
    );
    let skipped = |rule: &str, text_under_the_span: &str| UnevaluatedPlace {
        rule: RuleId::new(rule).unwrap(),
        explanation: "cannot check the run scripts under shell \"pwsh\"".to_owned(),
        document: "ci.yml".to_owned(),
        location: workflow.location_of("", text_under_the_span),
    };
    let analysis = AnalysisReport::new(
        Completeness::incomplete("the plugin timed out")
            .combined_with(Completeness::incomplete_at(
                "the action could not be fetched",
                workflow.location_of("", "steps"),
            ))
            .with_unevaluated_place(skipped("shellcheck", "run: a"))
            .with_unevaluated_place(skipped("invalid-output-file", "run: a"))
            .with_unevaluated_place(skipped("shellcheck", "run: b")),
    );
    let sentence_of_the_unevaluated_places_note = analysis.completeness.notes()[2].to_string();
    let located_in_the_workflow = |region: Value| {
        json!({
            "physicalLocation": {
                "artifactLocation": { "uri": "ci.yml" },
                "region": region,
            },
        })
    };
    similar_asserts::assert_eq!(
        actual: sarif_of_report(&workflow.project, &analysis)["runs"][0]["invocations"][0]
            ["toolExecutionNotifications"]
            .clone(),
        expected: json!([
            {
                "level": "note",
                "message": { "text": "the plugin timed out" },
            },
            {
                "level": "note",
                "message": { "text": "the action could not be fetched" },
                "locations": [located_in_the_workflow(region(1, 1, 1, 6))],
            },
            {
                "level": "note",
                "message": { "text": sentence_of_the_unevaluated_places_note },
                "locations": [
                    located_in_the_workflow(region(2, 5, 2, 11)),
                    located_in_the_workflow(region(3, 5, 3, 11)),
                ],
                "properties": { "rules": ["invalid-output-file", "shellcheck"] },
            },
        ]),
    );
}

#[test]
fn each_rule_defect_is_a_sarif_notification_at_level_error_before_the_notes_of_its_project() {
    let first = ProjectBuilder::new().build();
    let first_analysis = AnalysisReport::new(Completeness::incomplete("the plugin timed out"))
        .with_rule_defects(vec![
            RuleDefect::UndeclaredCode {
                rule: RuleId::new("sample-rule").unwrap(),
                code: "missing-code".to_owned(),
            },
            RuleDefect::InvalidFix {
                rule: RuleId::new("fixing-rule").unwrap(),
                defect: InvalidFix::NoEdits,
            },
        ]);
    let second = ProjectBuilder::new().build();
    let second_analysis = AnalysisReport::new(Completeness::complete()).with_rule_defects(vec![
        RuleDefect::Panicked {
            rule: RuleId::new("loud-rule").unwrap(),
            payload: PanicPayload::Text("index out of bounds".to_owned()),
        },
        RuleDefect::Panicked {
            rule: RuleId::new("quiet-rule").unwrap(),
            payload: PanicPayload::NotText,
        },
    ]);
    let sarif = sarif_of_projects(&[
        ProjectAnalysis {
            project: &first,
            analysis: &first_analysis,
        },
        ProjectAnalysis {
            project: &second,
            analysis: &second_analysis,
        },
    ]);
    similar_asserts::assert_eq!(
        actual: (
            sarif["runs"][0]["invocations"][0]["toolExecutionNotifications"].clone(),
            sarif["runs"][0]["results"].clone(),
        ),
        expected: (
            json!([
                {
                    "level": "error",
                    "message": {
                        "text": "rule sample-rule reported code missing-code, which it does not declare",
                    },
                    "properties": { "rules": ["sample-rule"] },
                },
                {
                    "level": "error",
                    "message": {
                        "text": format!(
                            "rule fixing-rule proposed an invalid fix: {}",
                            InvalidFix::NoEdits
                        ),
                    },
                    "properties": { "rules": ["fixing-rule"] },
                },
                {
                    "level": "note",
                    "message": { "text": "the plugin timed out" },
                },
                {
                    "level": "error",
                    "message": { "text": "rule loud-rule panicked: index out of bounds" },
                    "properties": { "rules": ["loud-rule"] },
                },
                {
                    "level": "error",
                    "message": { "text": "rule quiet-rule panicked" },
                    "properties": { "rules": ["quiet-rule"] },
                },
            ]),
            json!([]),
        ),
    );
}

/// The lifecycle object sits in the properties of a result, as `sarifResultProperties` of the Go
/// implementation carries it.
///
/// - [`sarif.go`, lines 68 to 72 and 223 to 225][go-sarif]
///
/// [go-sarif]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/output/sarif.go#L68-L225
#[test]
fn a_result_carries_the_lifecycle_report_of_its_finding_in_its_properties() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "runs-on: ubuntu-22.04\n");
    let at_the_runner = workflow.location_of("runs-on: ", "ubuntu-22.04");
    let results = sarif_results_of_findings(
        &workflow.project,
        vec![
            sample_error(at_the_runner, "the runner is retiring")
                .with_lifecycle(retiring_runner_lifecycle()),
            sample_error(at_the_runner, "the label is odd"),
        ],
    );
    similar_asserts::assert_eq!(
        actual: results
            .iter()
            .map(|result| result["properties"]["lifecycle"].clone())
            .collect::<Vec<_>>(),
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
            Value::Null,
        ],
    );
}
