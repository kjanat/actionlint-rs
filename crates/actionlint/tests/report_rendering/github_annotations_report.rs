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
use crate::sample_error;

fn rendered_annotations(file: &ProjectWithOneSourceFile, findings: Vec<Diagnostic>) -> String {
    rendered_findings(ReportFormat::GitHubAnnotations, &file.project, findings)
}

#[test]
fn an_error_a_warning_and_an_information_finding_become_error_warning_and_notice_commands() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
            jobs: {}
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![
                finding(
                    Severity::Information,
                    "sample-information",
                    workflow.location_of("jobs: ", "{}"),
                    "the jobs are empty",
                ),
                finding(
                    Severity::Warning,
                    "sample-warning",
                    workflow.location_of("name: ", "ci"),
                    "the name is short",
                ),
                finding(
                    Severity::Error,
                    "sample-error",
                    workflow.location_of("on: ", "push"),
                    "the trigger is wrong",
                ),
            ],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::the trigger is wrong\n",
            "::warning title=actionlint (sample-rule%3A sample warning),file=ci.yml,line=2,endLine=2,col=7,endColumn=9::the name is short\n",
            "::notice title=actionlint (sample-rule%3A sample information),file=ci.yml,line=3,endLine=3,col=7,endColumn=9::the jobs are empty\n",
        ),
    );
}

#[test]
fn an_annotation_escapes_percent_signs_and_line_breaks_in_its_message_and_separators_in_its_properties()
 {
    let workflow = ProjectWithOneSourceFile::named(
        "ci,1.yml",
        indoc! {r#"
            on: push
            name: 'a:b'
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![
                sample_error(
                    workflow.location_of("name: ", "'a:b'"),
                    indoc! {r#"
                        value 50% wrong:
                        second line"#},
                ),
                finding(
                    Severity::Warning,
                    "sample-warning",
                    workflow.location_of("on: ", "push"),
                    "carriage\rreturn",
                ),
            ],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=ci%2C1.yml,line=2,endLine=2,col=7,endColumn=12::",
            "value 50%25 wrong:%0A",
            "second line\n",
            "::warning title=actionlint (sample-rule%3A sample warning),file=ci%2C1.yml,line=1,endLine=1,col=5,endColumn=9::",
            "carriage%0Dreturn\n",
        ),
    );
}

#[test]
fn an_annotation_counts_its_columns_in_unicode_scalar_values() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "漢😀 = value\n");
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &notes,
            vec![sample_error(notes.location_of(" = ", "value"), "value is wrong")],
        ),
        expected: "::error title=actionlint (sample-rule%3A sample error),file=notes.txt,line=1,endLine=1,col=6,endColumn=11::value is wrong\n",
    );
}

#[test]
fn an_annotation_names_the_file_alone_for_a_span_that_splits_a_character_and_no_file_for_an_unknown_source()
 {
    let notes = ProjectWithOneSourceFile::named("notes.txt", "漢字\n");
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &notes,
            vec![
                sample_error(
                    location_inside_the_first_character_of(notes.file.source),
                    "inside a character",
                ),
                sample_error(location_in_a_source_no_project_holds(7), "unknown source"),
                sample_error(location_in_a_source_no_project_holds(7), "same unknown source"),
            ],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=notes.txt::inside a character\n",
            "::error title=actionlint (sample-rule%3A sample error)::unknown source\n",
            "::error title=actionlint (sample-rule%3A sample error)::same unknown source\n",
        ),
    );
}

#[test]
fn a_github_annotation_over_several_lines_names_both_lines_and_no_column() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![sample_error(
                workflow.location_of("on: ", "push\nname"),
                "two lines",
            )],
        ),
        expected: "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=2::two lines\n",
    );
}

#[test]
fn a_github_annotation_shows_the_help_text_in_its_own_block() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![sample_error(
                workflow.location_of("on: ", "push"),
                DiagnosticWording::stating("the condition is always true").with_help("remove it"),
            )],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
            "the condition is always true%0A",
            "%0A",
            "help: remove it\n",
        ),
    );
}

#[test]
fn a_github_annotation_lists_the_lines_of_each_fix_replacement_and_drops_blank_ones() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    let fix_over_two_edits = Fix::new(
        "Write the steps",
        FixApplicability::Safe,
        vec![
            TextEdit {
                location: workflow.location_of("on: ", "push"),
                replacement: indoc! {r#"
                    first

                      third
                "#}
                .to_owned(),
            },
            TextEdit {
                location: workflow.location_of("name: ", "ci"),
                replacement: "fourth".to_owned(),
            },
        ],
    )
    .unwrap();
    let fix_that_deletes = Fix::new(
        "Remove the name",
        FixApplicability::NeedsReview,
        vec![TextEdit {
            location: workflow.location_of("", "name: ci\n"),
            replacement: String::new(),
        }],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![
                sample_error(workflow.location_of("on: ", "push"), "the trigger is wrong")
                    .with_fix(fix_over_two_edits)
                    .with_fix(fix_that_deletes),
            ],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
            "the trigger is wrong%0A",
            "%0A",
            "fix: Write the steps%0A",
            "  first%0A",
            "    third%0A",
            "  fourth%0A",
            "%0A",
            "fix: Remove the name\n",
        ),
    );
}

#[test]
fn a_github_annotation_lists_each_place_a_finding_was_reported_through() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![
                sample_error(workflow.location_of("name: ", "ci"), "the name is short")
                    .with_reported_through(workflow.location_of("on: ", "push"))
                    .with_reported_through(location_in_a_source_no_project_holds(7)),
            ],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=2,endLine=2,col=7,endColumn=9::",
            "the name is short%0A",
            "%0A",
            "reported through:%0A",
            "  ci.yml:1:5%0A",
            "  <source 7>\n",
        ),
    );
}

#[test]
fn findings_that_github_shows_under_one_line_share_one_annotation() {
    let workflow = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            on: push
            name: ci
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![
                sample_error(workflow.location_of("", "on"), "first on line 1"),
                sample_error(workflow.location_of("", "name"), "on line 2"),
                sample_error(workflow.location_of("on: ", "push"), "second on line 1"),
                finding(
                    Severity::Warning,
                    "sample-warning",
                    workflow.location_of("on: ", "push"),
                    "a warning on line 1",
                ),
            ],
        ),
        expected: concat!(
            "::error title=actionlint (2 findings),file=ci.yml,line=1,endLine=1,col=1,endColumn=9::",
            "sample-rule: sample error%0A",
            "first on line 1%0A",
            "%0A",
            "sample-rule: sample error%0A",
            "second on line 1\n",
            "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=2,endLine=2,col=1,endColumn=5::on line 2\n",
            "::warning title=actionlint (sample-rule%3A sample warning),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::a warning on line 1\n",
        ),
    );
}

#[test]
fn github_annotations_write_an_error_reported_without_blocking_as_a_warning() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let at_the_trigger = workflow.location_of("on: ", "push");
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![
                finding(Severity::Error, "blocking-error", workflow.location_of("", "on"), "it blocks"),
                finding(Severity::Error, "dependency-error", at_the_trigger, "an error")
                    .with_blocking(Blocking::ReportedWithoutBlocking),
                finding(Severity::Warning, "dependency-warning", at_the_trigger, "a warning")
                    .with_blocking(Blocking::ReportedWithoutBlocking),
                finding(Severity::Information, "dependency-information", at_the_trigger, "a note")
                    .with_blocking(Blocking::ReportedWithoutBlocking),
            ],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A blocking error),file=ci.yml,line=1,endLine=1,col=1,endColumn=3::it blocks\n",
            "::warning title=actionlint (2 findings),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
            "sample-rule: dependency error (non-blocking)%0A",
            "an error%0A",
            "%0A",
            "sample-rule: dependency warning (non-blocking)%0A",
            "a warning\n",
            "::notice title=actionlint (sample-rule%3A dependency information (non-blocking)),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::a note\n",
        ),
    );
}

#[test]
fn a_github_annotation_breaks_a_long_message_line_between_words_at_120_columns() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![sample_error(
                workflow.location_of("on: ", "push"),
                concat!(
                    "the runner pastes this value into the script text, where its characters may change ",
                    "the script's syntax, also inside quotes, since the runner substitutes it before the ",
                    "shell reads the quotes",
                ),
            )],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
            "the runner pastes this value into the script text, where its characters may change the script's syntax, also inside%0A",
            "quotes, since the runner substitutes it before the shell reads the quotes\n",
        ),
    );
}

#[test]
fn a_github_annotation_breaks_a_long_help_line_between_words_at_120_columns() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![sample_error(
                workflow.location_of("on: ", "push"),
                DiagnosticWording::stating("the value is pasted").with_help(concat!(
                    "pass the value through an environment variable of the step and read that ",
                    "variable in the script, so the shell sees it as data",
                )),
            )],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
            "the value is pasted%0A",
            "%0A",
            "help: pass the value through an environment variable of the step and read that variable in the script, so the shell sees%0A",
            "it as data\n",
        ),
    );
}

#[test]
fn a_wide_character_counts_as_two_columns_where_a_message_line_breaks() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &workflow,
            vec![sample_error(
                workflow.location_of("on: ", "push"),
                concat!(
                    "漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字 ",
                    "漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字 ",
                    "漢字漢字漢字漢字漢字",
                ),
            )],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
            "漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字%0A",
            "漢字漢字漢字漢字漢字 漢字漢字漢字漢字漢字\n",
        ),
    );
}

fn file_of_numbered_steps(count: u32) -> ProjectWithOneSourceFile {
    let text: String = (1..=count)
        .map(|step| format!("step-{step:02}\n"))
        .collect();
    ProjectWithOneSourceFile::named("ci.yml", &text)
}

fn one_finding_per_numbered_step(
    file: &ProjectWithOneSourceFile,
    count: u32,
    severity: Severity,
    code: &str,
) -> Vec<Diagnostic> {
    (1..=count)
        .map(|step| {
            finding(
                severity,
                code,
                file.location_of("", &format!("step-{step:02}")),
                format!("finding {step:02}"),
            )
        })
        .collect()
}

fn annotation_of_each_numbered_step(command: &str, title: &str, steps: u32) -> String {
    (1..=steps)
        .map(|step| {
            format!(
                "::{command} title=actionlint ({title}),file=ci.yml,line={step},endLine={step},col=1,endColumn=8::finding {step:02}\n"
            )
        })
        .collect()
}

#[test]
fn the_tenth_error_annotation_lists_the_errors_past_the_nine_that_github_shows() {
    let file = file_of_numbered_steps(12);
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &file,
            one_finding_per_numbered_step(&file, 12, Severity::Error, "sample-error"),
        ),
        expected: [
            annotation_of_each_numbered_step("error", "sample-rule%3A sample error", 9).as_str(),
            "::error title=actionlint (3 more errors that GitHub shows no annotation for)::",
            "ci.yml:10:1: sample-rule: sample error: finding 10%0A",
            "ci.yml:11:1: sample-rule: sample error: finding 11%0A",
            "ci.yml:12:1: sample-rule: sample error: finding 12\n",
        ]
        .concat(),
    );
}

#[test]
fn the_list_of_errors_without_an_annotation_leaves_their_help_texts_out() {
    let file = file_of_numbered_steps(11);
    let findings = (1..=11)
        .map(|step| {
            sample_error(
                file.location_of("", &format!("step-{step:02}")),
                DiagnosticWording::stating(format!("finding {step:02}")).with_help("fix it"),
            )
        })
        .collect();
    let annotations_of_the_first_nine: String = (1..=9)
        .map(|step| {
            format!(
                "::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line={step},endLine={step},col=1,endColumn=8::finding {step:02}%0A%0Ahelp: fix it\n"
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: rendered_annotations(&file, findings),
        expected: [
            annotations_of_the_first_nine.as_str(),
            "::error title=actionlint (2 more errors that GitHub shows no annotation for)::",
            "ci.yml:10:1: sample-rule: sample error: finding 10%0A",
            "ci.yml:11:1: sample-rule: sample error: finding 11\n",
        ]
        .concat(),
    );
}

#[test]
fn ten_annotations_of_one_kind_are_all_shown() {
    let file = file_of_numbered_steps(10);
    similar_asserts::assert_eq!(
        actual: rendered_annotations(
            &file,
            one_finding_per_numbered_step(&file, 10, Severity::Warning, "sample-warning"),
        ),
        expected: annotation_of_each_numbered_step("warning", "sample-rule%3A sample warning", 10),
    );
}

#[test]
fn warnings_and_notices_past_the_nine_that_github_shows_get_a_list_of_their_own_kind() {
    let file = file_of_numbered_steps(11);
    let mut findings =
        one_finding_per_numbered_step(&file, 11, Severity::Information, "sample-information");
    findings.extend(one_finding_per_numbered_step(
        &file,
        11,
        Severity::Warning,
        "sample-warning",
    ));
    findings.extend(one_finding_per_numbered_step(
        &file,
        10,
        Severity::Error,
        "sample-error",
    ));
    similar_asserts::assert_eq!(
        actual: rendered_annotations(&file, findings),
        expected: [
            annotation_of_each_numbered_step("error", "sample-rule%3A sample error", 10).as_str(),
            annotation_of_each_numbered_step("warning", "sample-rule%3A sample warning", 9).as_str(),
            "::warning title=actionlint (2 more warnings that GitHub shows no annotation for)::",
            "ci.yml:10:1: sample-rule: sample warning: finding 10%0A",
            "ci.yml:11:1: sample-rule: sample warning: finding 11\n",
            annotation_of_each_numbered_step("notice", "sample-rule%3A sample information", 9)
                .as_str(),
            "::notice title=actionlint (2 more notices that GitHub shows no annotation for)::",
            "ci.yml:10:1: sample-rule: sample information: finding 10%0A",
            "ci.yml:11:1: sample-rule: sample information: finding 11\n",
        ]
        .concat(),
    );
}

#[test]
fn github_annotations_list_errors_then_warnings_then_notices_across_projects() {
    let first = ProjectWithOneSourceFile::named("first.yml", "on: push\n");
    let second = ProjectWithOneSourceFile::named("second.yml", "on: pull_request\n");
    let first_analysis = complete_report_of(vec![finding(
        Severity::Warning,
        "sample-warning",
        first.location_of("", "on"),
        "in the first project",
    )]);
    let second_analysis = complete_report_of(vec![sample_error(
        second.location_of("on: ", "pull_request"),
        "in the second project",
    )]);
    similar_asserts::assert_eq!(
        actual: rendered_projects(
            ReportFormat::GitHubAnnotations,
            &[
                ProjectAnalysis {
                    project: &first.project,
                    analysis: &first_analysis,
                },
                ProjectAnalysis {
                    project: &second.project,
                    analysis: &second_analysis,
                },
            ],
        ),
        expected: concat!(
            "::error title=actionlint (sample-rule%3A sample error),file=second.yml,line=1,endLine=1,col=5,endColumn=17::in the second project\n",
            "::warning title=actionlint (sample-rule%3A sample warning),file=first.yml,line=1,endLine=1,col=1,endColumn=3::in the first project\n",
        ),
    );
}

#[test]
fn github_annotations_print_no_note_about_incompleteness_and_no_rule_defect() {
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
        actual: rendered_report(ReportFormat::GitHubAnnotations, &workflow.project, &analysis),
        expected: "",
    );
}

#[test]
fn github_annotations_of_no_findings_are_empty() {
    let project = ProjectBuilder::new().build();
    let analysis = complete_report_of(Vec::new());
    similar_asserts::assert_eq!(
        actual: [
            rendered_projects(ReportFormat::GitHubAnnotations, &[]),
            rendered_report(ReportFormat::GitHubAnnotations, &project, &analysis),
        ],
        expected: ["", ""],
    );
}
