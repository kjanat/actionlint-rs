use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::render_check_summary;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::TextEdit;
use actionlint_linter::report::CheckReport;
use actionlint_linter::report::Finding;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_workflow::model::DocumentKind;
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

fn report_with_findings_of(severities: &[Severity]) -> CheckReport {
    complete_report_of(
        severities
            .iter()
            .copied()
            .map(finding_of_severity)
            .collect(),
    )
}

#[test]
fn check_summary_uses_singular_for_one_file_error_and_warning() {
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
fn check_summary_adds_up_files_and_findings_of_every_project() {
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
fn empty_check_summary_counts_zero_files_and_findings() {
    similar_asserts::assert_eq!(
        actual: render_check_summary(&[], ReportFormat::Pretty),
        expected: "Checked 0 files: 0 errors, 0 warnings\n",
    );
}

#[test]
fn check_summary_counts_project_and_dependency_findings_together_by_severity() {
    let project = project_with_workflow_files(&["ci.yml"]);
    let mut findings = vec![Finding::project(finding(
        Severity::Error,
        "project-error",
        location_in_a_source_no_project_holds(0),
        "a project error",
    ))];
    findings.extend(
        [Severity::Error, Severity::Warning, Severity::Information]
            .map(|severity| Finding::unresolved_dependency(finding_of_severity(severity))),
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
            Checked 1 file: 2 errors, 1 warning, 1 information
        "#},
    );
}

#[test]
fn check_summary_names_fix_command() {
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
