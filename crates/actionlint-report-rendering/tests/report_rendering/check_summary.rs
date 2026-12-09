use actionlint_analysis_engine::AnalysisReport;
use actionlint_diagnostic::{Blocking, Diagnostic, Severity};
use actionlint_project_model::{DocumentKind, DocumentRole, Project, ProjectBuilder};
use actionlint_report_rendering::{ProjectAnalysis, render_check_summary};
use indoc::indoc;

use crate::{complete_report_of, finding, location_in_a_source_no_project_holds};

fn project_with_workflow_files(names: &[&str]) -> Project {
    let mut builder = ProjectBuilder::new();
    for name in names {
        builder
            .add_document(
                *name,
                "on: push\n",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    builder.build()
}

fn finding_of_severity(severity: Severity) -> Diagnostic {
    finding(
        severity,
        "sample-code",
        location_in_a_source_no_project_holds(0),
        "a finding",
    )
}

fn report_with_findings_of(severities: &[Severity]) -> AnalysisReport {
    complete_report_of(
        severities
            .iter()
            .copied()
            .map(finding_of_severity)
            .collect(),
    )
}

#[test]
fn the_check_summary_names_one_file_one_error_and_one_warning_in_the_singular() {
    let project = project_with_workflow_files(&["ci.yml"]);
    let analysis = report_with_findings_of(&[Severity::Error, Severity::Warning]);
    similar_asserts::assert_eq!(
        actual: render_check_summary(
            &[ProjectAnalysis {
                project: &project,
                analysis: &analysis,
            }],
            0,
        ),
        expected: "Checked 1 file: 1 error, 1 warning, 0 information\n",
    );
}

#[test]
fn the_check_summary_adds_up_the_files_and_findings_of_every_project() {
    let first_project = project_with_workflow_files(&["ci.yml", "release.yml"]);
    let first_analysis =
        report_with_findings_of(&[Severity::Error, Severity::Warning, Severity::Information]);
    let second_project = project_with_workflow_files(&["pages.yml"]);
    let second_analysis =
        report_with_findings_of(&[Severity::Error, Severity::Warning, Severity::Information]);
    similar_asserts::assert_eq!(
        actual: render_check_summary(
            &[
                ProjectAnalysis {
                    project: &first_project,
                    analysis: &first_analysis,
                },
                ProjectAnalysis {
                    project: &second_project,
                    analysis: &second_analysis,
                },
            ],
            0,
        ),
        expected: "Checked 3 files: 2 errors, 2 warnings, 2 information\n",
    );
}

#[test]
fn the_check_summary_of_nothing_counts_zero_files_and_zero_findings() {
    similar_asserts::assert_eq!(
        actual: render_check_summary(&[], 0),
        expected: "Checked 0 files: 0 errors, 0 warnings, 0 information\n",
    );
}

#[test]
fn the_check_summary_says_how_many_findings_in_remote_files_are_hidden_and_how_to_show_them() {
    similar_asserts::assert_eq!(
        actual: [1, 36].map(|hidden_remote_findings| render_check_summary(&[], hidden_remote_findings)),
        expected: [
            indoc! {r#"
                Checked 0 files: 0 errors, 0 warnings, 0 information
                1 finding in remote files hidden
                    help: show them with --remote-findings all
            "#},
            indoc! {r#"
                Checked 0 files: 0 errors, 0 warnings, 0 information
                36 findings in remote files hidden
                    help: show them with --remote-findings all
            "#},
        ],
    );
}

#[test]
fn the_check_summary_counts_findings_reported_without_blocking_on_their_own_line() {
    let project = project_with_workflow_files(&["ci.yml"]);
    let mut findings = vec![finding_of_severity(Severity::Error)];
    findings.extend(
        [Severity::Error, Severity::Warning, Severity::Information].map(|severity| {
            finding_of_severity(severity).with_blocking(Blocking::ReportedWithoutBlocking)
        }),
    );
    let analysis = complete_report_of(findings);
    similar_asserts::assert_eq!(
        actual: render_check_summary(
            &[ProjectAnalysis {
                project: &project,
                analysis: &analysis,
            }],
            2,
        ),
        expected: indoc! {r#"
            Checked 1 file: 1 error, 0 warnings, 0 information
            non-blocking: 1 error, 1 warning, 1 information
            2 findings in remote files hidden
                help: show them with --remote-findings all
        "#},
    );
}
