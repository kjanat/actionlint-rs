use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::REPORT_FORMATS;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::render_check_summary;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Severity;
use indoc::indoc;

use crate::ProjectWithOneSourceFile;
use crate::complete_report_of;
use crate::finding;
use crate::location_inside_the_first_character_of;
use crate::rendered_findings;

fn workflow() -> ProjectWithOneSourceFile {
    ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            a: bad bad
            b: bad
            c: worse
            d: bad
        "#},
    )
}

fn bad_values(workflow: &ProjectWithOneSourceFile, texts_before: &[&str]) -> Vec<Diagnostic> {
    texts_before
        .iter()
        .map(|before| {
            finding(
                Severity::Error,
                "bad-value",
                workflow.location_of(before, "bad"),
                DiagnosticWording::stating("the value is bad").with_help("write a good one"),
            )
        })
        .collect()
}

#[test]
fn findings_with_the_same_wording_are_one_finding_that_names_the_other_lines() {
    let workflow = workflow();
    let mut findings = bad_values(&workflow, &["a: ", "a: bad ", "b: "]);
    findings.push(finding(
        Severity::Error,
        "bad-value",
        workflow.location_of("c: ", "worse"),
        "the value is worse",
    ));
    findings.extend(bad_values(&workflow, &["d: "]));
    let rendered = |format| rendered_findings(format, &workflow.project, findings.clone());
    similar_asserts::assert_eq!(
        actual: rendered(ReportFormat::Text),
        expected: indoc! {r#"
            ci.yml:1:4: error: the value is bad (also lines 2, 4) [sample-rule/bad-value]
                help: write a good one
            ci.yml:3:4: error: the value is worse [sample-rule/bad-value]
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered(ReportFormat::OneLine),
        expected: indoc! {r#"
            ci.yml:1:4: error: the value is bad (also lines 2, 4) [sample-rule/bad-value]
            ci.yml:3:4: error: the value is worse [sample-rule/bad-value]
        "#},
    );
    similar_asserts::assert_eq!(
        actual: rendered(ReportFormat::Pretty),
        expected: indoc! {r#"
            ci.yml:1:4: error: the value is bad (also lines 2, 4) [sample-rule/bad-value]
              |
            1 | a: bad bad
              |    ^^^
              = help: write a good one

            ci.yml:3:4: error: the value is worse [sample-rule/bad-value]
              |
            3 | c: worse
              |    ^^^^^

        "#},
    );
}

#[test]
fn the_check_summary_counts_findings_with_the_same_wording_as_the_report_prints_them() {
    let workflow = workflow();
    let analysis = complete_report_of(bad_values(&workflow, &["a: ", "a: bad ", "b: "]));
    let printed_once = "Checked 0 files: 1 error, 0 warnings\n";
    let printed_at_each_place = "Checked 0 files: 3 errors, 0 warnings\n";
    similar_asserts::assert_eq!(
        actual: REPORT_FORMATS.map(|format| {
            let checked = ProjectAnalysis {
                project: &workflow.project,
                analysis: &analysis,
            };
            (format, render_check_summary(&[checked], format))
        }),
        expected: [
            (ReportFormat::Pretty, printed_once),
            (ReportFormat::Text, printed_once),
            (ReportFormat::OneLine, printed_once),
            (ReportFormat::Gcc, printed_at_each_place),
            (ReportFormat::Json, printed_at_each_place),
            (ReportFormat::JsonLines, printed_at_each_place),
            (ReportFormat::Sarif, printed_at_each_place),
            (ReportFormat::GitHubAnnotations, printed_at_each_place),
        ]
        .map(|(format, summary)| (format, summary.to_owned())),
    );
}

#[test]
fn the_other_lines_keep_the_order_of_the_findings_and_name_each_line_once() {
    let workflow = workflow();
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::OneLine,
            &workflow.project,
            bad_values(&workflow, &["b: ", "d: ", "a: ", "d: ", "b: ", "a: bad "]),
        ),
        expected: "ci.yml:2:4: error: the value is bad (also lines 4, 1) [sample-rule/bad-value]\n",
    );
}

#[test]
fn a_finding_without_a_line_stands_apart_and_gathers_the_lines_of_later_findings() {
    let notes = ProjectWithOneSourceFile::named("notes.txt", concat!("漢\n", "bad\n"));
    let bad_value_at =
        |location| finding(Severity::Error, "bad-value", location, "the value is bad");
    let without_a_line = || bad_value_at(location_inside_the_first_character_of(notes.file.source));
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::OneLine,
            &notes.project,
            vec![
                without_a_line(),
                without_a_line(),
                bad_value_at(notes.location_of("", "bad")),
            ],
        ),
        expected: indoc! {r#"
            notes.txt: error: the value is bad (also line 2) [sample-rule/bad-value]
            notes.txt: error: the value is bad [sample-rule/bad-value]
        "#},
    );
}

#[test]
fn one_other_line_is_a_line_and_another_severity_is_another_finding() {
    let workflow = workflow();
    let mut findings = bad_values(&workflow, &["a: ", "b: "]);
    findings.extend(
        bad_values(&workflow, &["d: "])
            .into_iter()
            .map(|finding| finding.with_severity(Severity::Warning)),
    );
    similar_asserts::assert_eq!(
        actual: rendered_findings(ReportFormat::OneLine, &workflow.project, findings),
        expected: indoc! {r#"
            ci.yml:1:4: error: the value is bad (also line 2) [sample-rule/bad-value]
            ci.yml:4:4: warning: the value is bad [sample-rule/bad-value]
        "#},
    );
}

#[test]
fn an_editor_format_states_each_place_on_its_own_line() {
    let workflow = workflow();
    similar_asserts::assert_eq!(
        actual: rendered_findings(
            ReportFormat::Gcc,
            &workflow.project,
            bad_values(&workflow, &["a: ", "b: "]),
        ),
        expected: indoc! {r#"
            ci.yml:1:4: error: the value is bad [sample-rule/bad-value]
            ci.yml:1:4: note: write a good one
            ci.yml:2:4: error: the value is bad [sample-rule/bad-value]
            ci.yml:2:4: note: write a good one
        "#},
    );
}
