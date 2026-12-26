use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint_diagnostic::Blocking;
use actionlint_diagnostic::Completeness;
use actionlint_diagnostic::Diagnostic;
use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::InvalidFix;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::UnevaluatedPlace;
use actionlint_project_model::ProjectBuilder;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::rule_defects::PanicPayload;
use actionlint_rule_analysis::rule_defects::RuleDefect;
use indoc::indoc;

use crate::ProjectWithOneSourceFile;
use crate::complete_report_of;
use crate::finding;
use crate::finding_of_rule;
use crate::location_in_a_source_no_project_holds;
use crate::location_inside_the_first_character_of;
use crate::rendered_findings;
use crate::rendered_projects;
use crate::rendered_report;
use crate::sample_error;

const LINE_FORMATS: [ReportFormat; 3] =
    [ReportFormat::Text, ReportFormat::OneLine, ReportFormat::Gcc];

#[test]
fn the_text_report_prints_place_severity_statement_and_rule_of_each_finding() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Text,
            &workflow.project,
            vec![
                finding(
                    Severity::Error,
                    "sample-error",
                    workflow.location_of("on: ", "push"),
                    indoc! {r#"
                        the trigger is wrong:
                        second line"#},
                ),
                finding_of_rule(
                    "other-rule",
                    Severity::Warning,
                    "other-warning",
                    workflow.location_of("", "name"),
                    "the key is odd",
                ),
                finding(
                    Severity::Information,
                    "sample-information",
                    workflow.location_of("name: ", "ci"),
                    "the name is short",
                ),
            ],
        ),
        expected: indoc! {r#"
            ci.yml:1:5: error: the trigger is wrong:
            second line [sample-rule/sample-error]
            ci.yml:2:1: warning: the key is odd [other-rule/other-warning]
            ci.yml:2:7: information: the name is short [sample-rule/sample-information]
        "#},
    );
}

#[test]
fn the_oneline_report_joins_the_lines_of_a_statement_with_a_space() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::OneLine,
            &workflow.project,
            vec![
                sample_error(
                    workflow.location_of("on: ", "push"),
                    indoc! {r#"
                        the trigger is wrong:
                        second line"#},
                ),
                finding(
                    Severity::Warning,
                    "sample-warning",
                    workflow.location_of("", "on"),
                    "the key is odd",
                ),
                finding(
                    Severity::Information,
                    "sample-information",
                    workflow.location_of("", "on"),
                    "the key is short",
                ),
            ],
        ),
        expected: indoc! {r#"
            ci.yml:1:5: error: the trigger is wrong: second line [sample-rule/sample-error]
            ci.yml:1:1: warning: the key is odd [sample-rule/sample-warning]
            ci.yml:1:1: information: the key is short [sample-rule/sample-information]
        "#},
    );
}

#[test]
fn the_gcc_report_prints_one_line_for_a_statement_and_one_for_a_help_text_over_several_lines() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Gcc,
            &workflow.project,
            vec![sample_error(
                workflow.location_of("on: ", "push"),
                DiagnosticWording::stating(indoc! {r#"
                    key "first
                    second" is unknown"#})
                .with_help(indoc! {r#"
                    write "third
                    fourth""#}),
            )],
        ),
        expected: indoc! {r#"
            ci.yml:1:5: error: key "first second" is unknown [sample-rule/sample-error]
            ci.yml:1:5: note: write "third fourth"
        "#},
    );
}

#[test]
fn the_gcc_report_calls_an_information_finding_a_note() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Gcc,
            &workflow.project,
            vec![
                sample_error(workflow.location_of("on: ", "push"), "the trigger is wrong"),
                finding(
                    Severity::Warning,
                    "sample-warning",
                    workflow.location_of("", "on"),
                    "the key is odd",
                ),
                finding(
                    Severity::Information,
                    "sample-information",
                    workflow.location_of("", "on"),
                    "the key is short",
                ),
            ],
        ),
        expected: indoc! {r#"
            ci.yml:1:5: error: the trigger is wrong [sample-rule/sample-error]
            ci.yml:1:1: warning: the key is odd [sample-rule/sample-warning]
            ci.yml:1:1: note: the key is short [sample-rule/sample-information]
        "#},
    );
}

#[test]
fn a_line_names_the_start_of_the_span_and_counts_its_column_in_unicode_scalar_values() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", concat!("漢😀 = value\r\n", "last"));
    let findings = || {
        vec![
            sample_error(notes.location_of(" = ", "value"), "after two characters"),
            sample_error(notes.location_of("", "value\r\nla"), "over two lines"),
            sample_error(notes.location_of("last", ""), "empty at the end"),
        ]
    };
    similar_asserts::assert_eq!(
        actual: LINE_FORMATS.map(|format| rendered_findings(format, &notes.project, findings())),
        expected: [
            indoc! {r#"
                notes.txt:1:6: error: after two characters [sample-rule/sample-error]
                notes.txt:1:6: error: over two lines [sample-rule/sample-error]
                notes.txt:2:5: error: empty at the end [sample-rule/sample-error]
            "#};
            3
        ],
    );
}

#[test]
fn a_line_has_no_position_for_a_span_that_splits_a_character_or_lies_in_an_unknown_source() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "漢字\n");
    let findings = || {
        vec![
            sample_error(
                location_inside_the_first_character_of(notes.file.source),
                "inside a character",
            ),
            sample_error(location_in_a_source_no_project_holds(7), "unknown source"),
        ]
    };
    similar_asserts::assert_eq!(
        actual: LINE_FORMATS.map(|format| rendered_findings(format, &notes.project, findings())),
        expected: [
            indoc! {r#"
                notes.txt: error: inside a character [sample-rule/sample-error]
                <source 7>: error: unknown source [sample-rule/sample-error]
            "#};
            3
        ],
    );
}

fn rendered_finding_with_a_help_text(format: ReportFormat) -> String {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    rendered_findings(
        format,
        &workflow.project,
        vec![sample_error(
            workflow.location_of("on: ", "push"),
            DiagnosticWording::stating("the condition is always true").with_help("remove it"),
        )],
    )
}

#[test]
fn the_text_report_prints_the_help_text_on_its_own_line() {
    similar_asserts::assert_eq!(
        actual: rendered_finding_with_a_help_text(ReportFormat::Text),
        expected: indoc! {r#"
            ci.yml:1:5: error: the condition is always true [sample-rule/sample-error]
                help: remove it
        "#},
    );
}

#[test]
fn the_oneline_report_prints_one_line_for_a_finding_and_leaves_the_help_text_out() {
    similar_asserts::assert_eq!(
        actual: rendered_finding_with_a_help_text(ReportFormat::OneLine),
        expected: "ci.yml:1:5: error: the condition is always true [sample-rule/sample-error]\n",
    );
}

#[test]
fn the_gcc_report_prints_the_help_text_as_a_note_at_the_same_position() {
    similar_asserts::assert_eq!(
        actual: rendered_finding_with_a_help_text(ReportFormat::Gcc),
        expected: indoc! {r#"
            ci.yml:1:5: error: the condition is always true [sample-rule/sample-error]
            ci.yml:1:5: note: remove it
        "#},
    );
}

fn findings_of_each_severity_reported_without_blocking(
    workflow: &ProjectWithOneSourceFile,
) -> Vec<Diagnostic> {
    let at_the_trigger = workflow.location_of("on: ", "push");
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
    ]
}

#[test]
fn text_and_oneline_reports_mark_each_finding_reported_without_blocking_after_its_severity() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: [ReportFormat::Text, ReportFormat::OneLine].map(|format| {
            rendered_findings(
                format,
                &workflow.project,
                findings_of_each_severity_reported_without_blocking(&workflow),
            )
        }),
        expected: [
            indoc! {r#"
                ci.yml:1:5: error: it blocks [sample-rule/blocking-error]
                ci.yml:1:5: error (non-blocking): it is reported [sample-rule/dependency-error]
                ci.yml:1:5: warning (non-blocking): it is reported [sample-rule/dependency-warning]
                ci.yml:1:5: information (non-blocking): it is reported [sample-rule/dependency-information]
            "#};
            2
        ],
    );
}

#[test]
fn the_gcc_report_writes_an_error_reported_without_blocking_as_a_warning() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Gcc,
            &workflow.project,
            findings_of_each_severity_reported_without_blocking(&workflow),
        ),
        expected: indoc! {r#"
            ci.yml:1:5: error: it blocks [sample-rule/blocking-error]
            ci.yml:1:5: warning: it is reported [sample-rule/dependency-error, non-blocking]
            ci.yml:1:5: warning: it is reported [sample-rule/dependency-warning, non-blocking]
            ci.yml:1:5: note: it is reported [sample-rule/dependency-information, non-blocking]
        "#},
    );
}

#[test]
fn a_line_report_lists_the_findings_of_each_project_in_the_order_of_the_projects() {
    let first = ProjectWithOneSourceFile::named("first.yml", "on: push\n");
    let second = ProjectWithOneSourceFile::named("second.yml", "on: pull_request\n");
    let first_analysis = complete_report_of(vec![sample_error(
        first.location_of("", "on"),
        "in the first project",
    )]);
    let second_analysis = complete_report_of(vec![sample_error(
        second.location_of("on: ", "pull_request"),
        "in the second project",
    )]);
    let projects = [
        ProjectAnalysis {
            project: &first.project,
            analysis: &first_analysis,
        },
        ProjectAnalysis {
            project: &second.project,
            analysis: &second_analysis,
        },
    ];
    similar_asserts::assert_eq!(
        actual: LINE_FORMATS.map(|format| rendered_projects(format, &projects)),
        expected: [
            indoc! {r#"
                first.yml:1:1: error: in the first project [sample-rule/sample-error]
                second.yml:1:5: error: in the second project [sample-rule/sample-error]
            "#};
            3
        ],
    );
}

#[test]
fn a_line_report_prints_no_note_about_incompleteness_and_no_rule_defect() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let analysis = AnalysisReport::new(
        Completeness::incomplete("the plugin timed out").with_unevaluated_place(UnevaluatedPlace {
            rule: RuleId::new("shellcheck").unwrap(),
            explanation: "cannot check the run scripts under shell \"pwsh\"".to_owned(),
            document: "ci.yml".to_owned(),
            location: workflow.location_of("on: ", "push"),
        }),
    )
    .with_rule_defects(vec![
        RuleDefect::UndeclaredCode {
            rule: RuleId::new("sample-rule").unwrap(),
            code: "missing-code".to_owned(),
        },
        RuleDefect::InvalidFix {
            rule: RuleId::new("sample-rule").unwrap(),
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
        actual: LINE_FORMATS.map(|format| rendered_report(format, &workflow.project, &analysis)),
        expected: ["", "", ""],
    );
}

#[test]
fn a_line_report_of_no_findings_is_empty() {
    let project = ProjectBuilder::new().build();
    let analysis = complete_report_of(Vec::new());
    similar_asserts::assert_eq!(
        actual: LINE_FORMATS.map(|format| {
            [
                rendered_projects(format, &[]),
                rendered_report(format, &project, &analysis),
            ]
        }),
        expected: [["", ""], ["", ""], ["", ""]],
    );
}
