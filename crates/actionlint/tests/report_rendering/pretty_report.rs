use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::TerminalColors;
use actionlint::report_rendering::render_incompleteness_note_lines;
use actionlint::report_rendering::render_pretty_report;
use actionlint::report_rendering::render_rule_defect_lines;
use actionlint_diagnostic::Blocking;
use actionlint_diagnostic::Completeness;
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
use crate::location_in_a_source_no_project_holds;
use crate::location_inside_the_first_character_of;
use crate::rendered_findings;
use crate::rendered_projects;
use crate::rendered_report;
use crate::retiring_runner_lifecycle;
use crate::sample_error;

#[test]
fn the_pretty_report_prints_place_severity_statement_and_rule_above_the_line_with_carets() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &workflow.project,
            vec![
                finding(
                    Severity::Error,
                    "sample-error",
                    workflow.location_of("on: ", "push"),
                    "the trigger is wrong",
                ),
                finding(
                    Severity::Warning,
                    "sample-warning",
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
            ci.yml:1:5: error: the trigger is wrong [sample-rule/sample-error]
              |
            1 | on: push
              |     ^^^^

            ci.yml:2:1: warning: the key is odd [sample-rule/sample-warning]
              |
            2 | name: ci
              | ^^^^

            ci.yml:2:7: information: the name is short [sample-rule/sample-information]
              |
            2 | name: ci
              |       ^^

        "#},
    );
}

#[test]
fn carets_stand_under_a_span_that_follows_a_tab_and_wide_characters() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "\t漢字 = value\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &notes.project,
            vec![sample_error(notes.location_of(" = ", "value"), "value is wrong")],
        ),
        expected: concat!(
            "notes.txt:1:7: error: value is wrong [sample-rule/sample-error]\n",
            "  |\n",
            "1 | \t漢字 = value\n",
            "  | \t       ^^^^^\n",
            "\n",
        ),
    );
}

#[test]
fn a_wide_character_under_the_span_gets_two_carets() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "key: 漢字\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &notes.project,
            vec![sample_error(notes.location_of("key: ", "漢字"), "value is wrong")],
        ),
        expected: indoc! {r#"
            notes.txt:1:6: error: value is wrong [sample-rule/sample-error]
              |
            1 | key: 漢字
              |      ^^^^

        "#},
    );
}

#[test]
fn a_span_over_several_lines_gets_carets_to_the_end_of_its_first_line() {
    let notes =
        ProjectWithOneSourceFile::named("notes.txt", concat!("first line\r\n", "second line\r\n"));
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &notes.project,
            vec![sample_error(
                notes.location_of("first ", "line\r\nsecond"),
                "spans lines",
            )],
        ),
        expected: indoc! {r#"
            notes.txt:1:7: error: spans lines [sample-rule/sample-error]
              |
            1 | first line
              |       ^^^^

        "#},
    );
}

#[test]
fn an_empty_span_at_the_end_of_the_text_gets_one_caret() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "last");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &notes.project,
            vec![sample_error(notes.location_of("last", ""), "at the end")],
        ),
        expected: indoc! {r#"
            notes.txt:1:5: error: at the end [sample-rule/sample-error]
              |
            1 | last
              |     ^

        "#},
    );
}

#[test]
fn the_gutter_is_as_wide_as_the_line_number() {
    let ten_lines = ProjectWithOneSourceFile::named(
        "ten.txt",
        indoc! {r#"
            line 1
            line 2
            line 3
            line 4
            line 5
            line 6
            line 7
            line 8
            line 9
            line 10
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &ten_lines.project,
            vec![sample_error(ten_lines.location_of("line ", "10"), "tenth line")],
        ),
        expected: indoc! {r#"
            ten.txt:10:6: error: tenth line [sample-rule/sample-error]
               |
            10 | line 10
               |      ^^

        "#},
    );
}

#[test]
fn a_span_that_splits_a_character_gets_the_file_name_without_a_position_or_an_excerpt() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "漢字\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &notes.project,
            vec![sample_error(
                location_inside_the_first_character_of(notes.file.source),
                "inside a character",
            )],
        ),
        expected: indoc! {r#"
            notes.txt: error: inside a character [sample-rule/sample-error]

        "#},
    );
}

#[test]
fn a_finding_in_a_source_the_project_lacks_is_named_by_the_number_of_that_source() {
    let project = ProjectBuilder::new().build();
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &project,
            vec![sample_error(
                location_in_a_source_no_project_holds(99),
                "unknown source",
            )],
        ),
        expected: indoc! {r#"
            <source 99>: error: unknown source [sample-rule/sample-error]

        "#},
    );
}

#[test]
fn the_pretty_report_prints_the_help_text_under_the_excerpt() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &workflow.project,
            vec![sample_error(
                workflow.location_of("on: ", "push"),
                DiagnosticWording::stating("the condition is always true").with_help("remove it"),
            )],
        ),
        expected: indoc! {r#"
            ci.yml:1:5: error: the condition is always true [sample-rule/sample-error]
              |
            1 | on: push
              |     ^^^^
              = help: remove it

        "#},
    );
}

#[test]
fn each_place_a_finding_was_reported_through_gets_a_line_above_the_help_text() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &workflow.project,
            vec![
                sample_error(
                    workflow.location_of("name: ", "ci"),
                    DiagnosticWording::stating("the name is short").with_help("write a longer one"),
                )
                .with_reported_through(workflow.location_of("on: ", "push"))
                .with_reported_through(location_in_a_source_no_project_holds(7)),
                sample_error(location_in_a_source_no_project_holds(7), "unknown source")
                    .with_reported_through(workflow.location_of("", "on")),
            ],
        ),
        expected: indoc! {r#"
            ci.yml:2:7: error: the name is short [sample-rule/sample-error]
              |
            2 | name: ci
              |       ^^
              = reported through ci.yml:1:5
              = reported through <source 7>
              = help: write a longer one

            <source 7>: error: unknown source [sample-rule/sample-error]
             = reported through ci.yml:1:1

        "#},
    );
}

#[test]
fn the_pretty_report_marks_each_finding_reported_without_blocking() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let at_the_trigger = workflow.location_of("on: ", "push");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &workflow.project,
            vec![
                finding(Severity::Error, "blocking-error", at_the_trigger, "it blocks"),
                finding(Severity::Error, "dependency-error", at_the_trigger, "it is reported")
                    .with_blocking(Blocking::ReportedWithoutBlocking),
                finding(Severity::Warning, "dependency-warning", at_the_trigger, "it is reported")
                    .with_blocking(Blocking::ReportedWithoutBlocking),
                finding(
                    Severity::Information,
                    "dependency-information",
                    at_the_trigger,
                    "it is reported",
                )
                .with_blocking(Blocking::ReportedWithoutBlocking),
            ],
        ),
        expected: indoc! {r#"
            ci.yml:1:5: error: it blocks [sample-rule/blocking-error]
              |
            1 | on: push
              |     ^^^^

            ci.yml:1:5: error (non-blocking): it is reported [sample-rule/dependency-error]
              |
            1 | on: push
              |     ^^^^

            ci.yml:1:5: warning (non-blocking): it is reported [sample-rule/dependency-warning]
              |
            1 | on: push
              |     ^^^^

            ci.yml:1:5: information (non-blocking): it is reported [sample-rule/dependency-information]
              |
            1 | on: push
              |     ^^^^

        "#},
    );
}

#[test]
fn the_pretty_report_holds_the_findings_and_the_tool_lines_hold_rule_defects_and_notes() {
    let first = ProjectWithOneSourceFile::named("first.yml", "on: push\n");
    let second = ProjectWithOneSourceFile::named("second.yml", "on: pull_request\n");
    let first_analysis = AnalysisReport::new(Completeness::incomplete("the plugin timed out"))
        .with_diagnostics(vec![sample_error(
            first.location_of("", "on"),
            "in the first project",
        )])
        .with_rule_defects(vec![RuleDefect::UndeclaredCode {
            rule: RuleId::new("sample-rule").unwrap(),
            code: "missing-code".to_owned(),
        }]);
    let second_analysis = AnalysisReport::new(Completeness::complete())
        .with_diagnostics(vec![sample_error(
            second.location_of("", "on"),
            "in the second project",
        )])
        .with_rule_defects(vec![RuleDefect::InvalidFix {
            rule: RuleId::new("other-rule").unwrap(),
            defect: InvalidFix::NoEdits,
        }]);
    let words_of_the_fix_defect = InvalidFix::NoEdits.to_string();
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
        actual: rendered_projects(ReportFormat::Pretty, &projects),
        expected: indoc! {r#"
            first.yml:1:1: error: in the first project [sample-rule/sample-error]
              |
            1 | on: push
              | ^^

            second.yml:1:1: error: in the second project [sample-rule/sample-error]
              |
            1 | on: pull_request
              | ^^

        "#},
    );
    similar_asserts::assert_eq!(
        actual: (
            render_rule_defect_lines(&projects, TerminalColors::Disabled),
            render_incompleteness_note_lines(&projects, TerminalColors::Disabled),
        ),
        expected: (
            indoc::formatdoc! {r#"
                rule defect: rule sample-rule reported code missing-code, which it does not declare
                rule defect: rule other-rule proposed an invalid fix: {words_of_the_fix_defect}
            "#},
            "note: the analysis is incomplete: the plugin timed out\n".to_owned(),
        ),
    );
}

#[test]
fn the_pretty_report_names_a_rule_that_panicked_with_its_message_when_it_has_one() {
    let project = ProjectBuilder::new().build();
    let analysis = AnalysisReport::new(Completeness::complete()).with_rule_defects(vec![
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
        actual: render_rule_defect_lines(
            &[ProjectAnalysis {
                project: &project,
                analysis: &analysis,
            }],
            TerminalColors::Disabled,
        ),
        expected: indoc! {r#"
            rule defect: rule loud-rule panicked: index out of bounds
            rule defect: rule quiet-rule panicked
        "#},
    );
}

#[test]
fn unevaluated_rules_for_one_reason_get_one_note_line_with_every_place() {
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
        Completeness::complete()
            .with_unevaluated_place(skipped("shellcheck", "run: a"))
            .with_unevaluated_place(skipped("invalid-output-file", "run: a"))
            .with_unevaluated_place(skipped("shellcheck", "run: b")),
    );
    let sentence_of_the_note = analysis.completeness.notes()[0].to_string();
    similar_asserts::assert_eq!(
        actual: (
            rendered_report(ReportFormat::Pretty, &workflow.project, &analysis),
            render_incompleteness_note_lines(
                &[ProjectAnalysis {
                    project: &workflow.project,
                    analysis: &analysis,
                }],
                TerminalColors::Disabled,
            ),
        ),
        expected: (
            String::new(),
            format!(
                "note: the analysis is incomplete: {sentence_of_the_note} (at ci.yml:2:5, ci.yml:3:5)\n"
            ),
        ),
    );
}

#[test]
fn the_pretty_report_of_no_findings_is_empty() {
    let project = ProjectBuilder::new().build();
    let analysis = complete_report_of(Vec::new());
    similar_asserts::assert_eq!(
        actual: [
            rendered_projects(ReportFormat::Pretty, &[]),
            rendered_report(ReportFormat::Pretty, &project, &analysis),
        ],
        expected: ["", ""],
    );
}

#[test]
fn colors_mark_the_place_the_severity_the_rule_the_gutter_and_the_carets() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    let analysis = AnalysisReport::new(Completeness::incomplete("the plugin timed out"))
        .with_diagnostics(vec![
            finding(
                Severity::Error,
                "sample-error",
                workflow.location_of("on: ", "push"),
                "the trigger is wrong",
            ),
            finding(
                Severity::Warning,
                "sample-warning",
                workflow.location_of("", "name"),
                "the key is odd",
            ),
            finding(
                Severity::Information,
                "sample-information",
                workflow.location_of("name: ", "ci"),
                "the name is short",
            )
            .with_blocking(Blocking::ReportedWithoutBlocking),
        ])
        .with_rule_defects(vec![RuleDefect::UndeclaredCode {
            rule: RuleId::new("sample-rule").unwrap(),
            code: "missing-code".to_owned(),
        }]);
    let projects = [ProjectAnalysis {
        project: &workflow.project,
        analysis: &analysis,
    }];
    similar_asserts::assert_eq!(
        actual: [
            render_pretty_report(&projects, TerminalColors::Enabled),
            render_rule_defect_lines(&projects, TerminalColors::Enabled),
            render_incompleteness_note_lines(&projects, TerminalColors::Enabled),
        ],
        expected: [
            concat!(
            "\x1b[1mci.yml:1:5\x1b[0m: \x1b[1;31merror\x1b[0m: the trigger is wrong \x1b[2m[sample-rule/sample-error]\x1b[0m\n",
            "\x1b[1;34m  |\x1b[0m\n",
            "\x1b[1;34m1 |\x1b[0m on: push\n",
            "\x1b[1;34m  |\x1b[0m     \x1b[1;31m^^^^\x1b[0m\n",
            "\n",
            "\x1b[1mci.yml:2:1\x1b[0m: \x1b[1;33mwarning\x1b[0m: the key is odd \x1b[2m[sample-rule/sample-warning]\x1b[0m\n",
            "\x1b[1;34m  |\x1b[0m\n",
            "\x1b[1;34m2 |\x1b[0m name: ci\n",
            "\x1b[1;34m  |\x1b[0m \x1b[1;33m^^^^\x1b[0m\n",
            "\n",
            "\x1b[1mci.yml:2:7\x1b[0m: \x1b[1;36minformation\x1b[0m \x1b[2m(non-blocking)\x1b[0m: the name is short \x1b[2m[sample-rule/sample-information]\x1b[0m\n",
            "\x1b[1;34m  |\x1b[0m\n",
            "\x1b[1;34m2 |\x1b[0m name: ci\n",
            "\x1b[1;34m  |\x1b[0m       \x1b[1;36m^^\x1b[0m\n",
            "\n",
            )
            .to_owned(),
            "\x1b[1;31mrule defect\x1b[0m: rule sample-rule reported code missing-code, which it does not declare\n"
                .to_owned(),
            "\x1b[1;36mnote\x1b[0m: the analysis is incomplete: the plugin timed out\n".to_owned(),
        ],
    );
}

#[test]
fn the_pretty_report_prints_the_lifecycle_event_and_each_started_policy_below_the_help() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "runs-on: ubuntu-22.04\n");
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Pretty,
            &workflow.project,
            vec![
                sample_error(
                    workflow.location_of("runs-on: ", "ubuntu-22.04"),
                    DiagnosticWording::stating("the runner is retiring").with_help("move on"),
                )
                .with_lifecycle(retiring_runner_lifecycle()),
            ],
        ),
        expected: indoc! {r#"
            ci.yml:1:10: error: the runner is retiring [sample-rule/sample-error]
              |
            1 | runs-on: ubuntu-22.04
              |          ^^^^^^^^^^^^
              = help: move on
              = lifecycle: support-ends on 2026-12-01 (https://example.com/notice)
              = policy: retirement-warning (optional), starts 2026-09-01, from project
              = policy: retirement-required (required), starts 2026-11-01, from organization

        "#},
    );
}
