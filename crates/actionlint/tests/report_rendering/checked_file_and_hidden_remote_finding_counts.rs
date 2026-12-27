use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::REPORT_COLUMN_UNIT;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::ReportOptions;
use actionlint::report_rendering::TerminalColors;
use actionlint::report_rendering::json_report;
use actionlint::report_rendering::render_incompleteness_note_lines;
use actionlint::report_rendering::render_report;
use actionlint::report_rendering::render_rule_defect_lines;
use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::RuleId;
use actionlint_linter::defects::RuleDefect;
use actionlint_linter::report::AnalysisReport;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

fn project_of_workflows(names: &[&str]) -> Project {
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
    builder
        .add_source(".github/actionlint.toml", "plugins = []\n")
        .unwrap();
    builder.build()
}

fn report_without_findings() -> AnalysisReport {
    AnalysisReport::new(Completeness::complete())
}

fn rendered(format: ReportFormat, projects: &[ProjectAnalysis<'_>], hidden: usize) -> String {
    render_report(
        format,
        projects,
        ReportOptions {
            colors: TerminalColors::Disabled,
            tool_version: "9.8.7",
            hidden_remote_findings: hidden,
        },
    )
    .unwrap()
}

#[test]
fn the_json_report_and_the_json_lines_summary_count_checked_files_and_hidden_remote_findings() {
    let two_workflows = project_of_workflows(&["ci.yml", "release.yml"]);
    let one_workflow = project_of_workflows(&["nightly.yml"]);
    let report = report_without_findings();
    let projects = [
        ProjectAnalysis {
            project: &two_workflows,
            analysis: &report,
        },
        ProjectAnalysis {
            project: &one_workflow,
            analysis: &report,
        },
    ];
    similar_asserts::assert_eq!(
        actual: rendered(ReportFormat::Json, &projects, 4),
        expected: concat!(
            r#"{"column_unit":"unicode-scalar-values","complete":true,"reasons_for_incompleteness":[],"#,
            r#""diagnostics":[],"rule_defects":[],"checked_files":3,"hidden_remote_findings":4}"#,
            "\n",
        ),
    );
    similar_asserts::assert_eq!(
        actual: rendered(ReportFormat::JsonLines, &projects, 4),
        expected: concat!(
            r#"{"type":"summary","column_unit":"unicode-scalar-values","complete":true,"#,
            r#""reasons_for_incompleteness":[],"rule_defects":[],"checked_files":3,"hidden_remote_findings":4}"#,
            "\n",
        ),
    );
    let typed = json_report(&[], 0, REPORT_COLUMN_UNIT);
    similar_asserts::assert_eq!(
        actual: (typed.checked_files, typed.hidden_remote_findings),
        expected: (0, 0),
    );
}

#[test]
fn rule_defect_lines_and_incompleteness_note_lines_render_apart_from_the_pretty_report() {
    let first = project_of_workflows(&["ci.yml"]);
    let second = project_of_workflows(&["nightly.yml"]);
    let with_a_defect_and_a_note =
        AnalysisReport::new(Completeness::incomplete("the cache holds no answer"))
            .with_rule_defects(vec![RuleDefect::UndeclaredCode {
                rule: RuleId::new("sample-rule").unwrap(),
                code: "missing".to_owned(),
            }]);
    let with_a_note = AnalysisReport::new(Completeness::incomplete("the plugin stopped"));
    let projects = [
        ProjectAnalysis {
            project: &first,
            analysis: &with_a_defect_and_a_note,
        },
        ProjectAnalysis {
            project: &second,
            analysis: &with_a_note,
        },
    ];
    let defect_lines = render_rule_defect_lines(&projects, TerminalColors::Disabled);
    let note_lines = render_incompleteness_note_lines(&projects, TerminalColors::Disabled);
    similar_asserts::assert_eq!(
        actual: defect_lines.as_str(),
        expected: "rule defect: rule sample-rule reported code missing, which it does not declare\n",
    );
    similar_asserts::assert_eq!(
        actual: note_lines.as_str(),
        expected: indoc! {"
            note: the analysis is incomplete: the cache holds no answer
            note: the analysis is incomplete: the plugin stopped
        "},
    );
    similar_asserts::assert_eq!(
        actual: rendered(ReportFormat::Pretty, &projects, 0),
        expected: "",
    );
    similar_asserts::assert_eq!(
        actual: render_rule_defect_lines(&projects[1..], TerminalColors::Disabled),
        expected: "",
    );
}
