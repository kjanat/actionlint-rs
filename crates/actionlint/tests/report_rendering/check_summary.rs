use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::render_check_summary;
use actionlint_analysis::analysis_report::AnalysisReport;
use actionlint_diagnostics::Blocking;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::TextEdit;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

use crate::complete_report_of;
use crate::finding;
use crate::location_in_a_source_no_project_holds;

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
            ReportFormat::Pretty,
        ),
        expected: "Checked 1 file: 1 error, 1 warning\n",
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
            ReportFormat::Pretty,
        ),
        expected: "Checked 3 files: 2 errors, 2 warnings, 2 information\n",
    );
}

#[test]
fn the_check_summary_of_nothing_counts_zero_files_and_zero_findings() {
    similar_asserts::assert_eq!(
        actual: render_check_summary(&[], ReportFormat::Pretty),
        expected: "Checked 0 files: 0 errors, 0 warnings\n",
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
            ReportFormat::Pretty,
        ),
        expected: indoc! {r#"
            Checked 1 file: 1 error, 0 warnings
            non-blocking: 1 error, 1 warning, 1 information
        "#},
    );
}

#[test]
fn the_check_summary_names_the_command_that_applies_the_fixes_of_the_findings() {
    use FixApplicability::NeedsReview;
    use FixApplicability::Safe;
    let project = project_with_workflow_files(&["ci.yml"]);
    let summary_with_fixes = |fixes_of_each_finding: &[&[FixApplicability]]| {
        let findings = fixes_of_each_finding
            .iter()
            .enumerate()
            .map(|(number, applicabilities)| {
                applicabilities.iter().fold(
                    finding(
                        Severity::Error,
                        "sample-code",
                        location_in_a_source_no_project_holds(0),
                        format!("finding {number}"),
                    ),
                    |finding, applicability| {
                        let edit = TextEdit {
                            location: finding.origin(),
                            replacement: "b".to_owned(),
                        };
                        finding.with_fix(Fix::new("Write b", *applicability, vec![edit]).unwrap())
                    },
                )
            })
            .collect();
        let analysis = complete_report_of(findings);
        render_check_summary(
            &[ProjectAnalysis {
                project: &project,
                analysis: &analysis,
            }],
            ReportFormat::Text,
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            summary_with_fixes(&[&[Safe], &[]]),
            summary_with_fixes(&[&[NeedsReview], &[]]),
            summary_with_fixes(&[&[Safe, NeedsReview], &[NeedsReview]]),
        ],
        expected: [
            indoc! {r#"
                Checked 1 file: 2 errors, 0 warnings
                "actionlint fix" can fix 1 of them
            "#},
            indoc! {r#"
                Checked 1 file: 2 errors, 0 warnings
                "actionlint fix --include-suggested" can fix 1 of them
            "#},
            indoc! {r#"
                Checked 1 file: 2 errors, 0 warnings
                "actionlint fix" can fix 1 of them, "actionlint fix --include-suggested" 1 more
            "#},
        ]
    );
}
