mod check_summary;
mod checked_file_and_hidden_remote_finding_counts;
mod github_annotations_report;
mod json_lines_report;
mod json_report;
mod line_reports;
mod pretty_report;
mod report_format_names;
mod sarif_report;

use actionlint_analysis_engine::AnalysisReport;
use actionlint_diagnostic::{
    Completeness, Diagnostic, DiagnosticCode, DiagnosticWording, Location, RuleId, Severity,
};
use actionlint_project_model::{Project, ProjectBuilder};
use actionlint_report_rendering::{
    ProjectAnalysis, ReportFormat, ReportOptions, TerminalColors, render_report,
};
use actionlint_source_text::{ByteOffset, SourceId, Span};

const TOOL_VERSION_IN_THESE_TESTS: &str = "9.8.7";

struct SourceFileInAProject {
    source: SourceId,
    text: String,
}

impl SourceFileInAProject {
    fn added_to(builder: &mut ProjectBuilder, name: &str, text: &str) -> Self {
        Self {
            source: builder.add_source(name, text).unwrap(),
            text: text.to_owned(),
        }
    }

    fn location_of(&self, text_before: &str, text_under_the_span: &str) -> Location {
        let searched = format!("{text_before}{text_under_the_span}");
        let Some(found) = self.text.find(&searched) else {
            panic!("{searched:?} does not occur in {:?}", self.text)
        };
        let start = found + text_before.len();
        let end = start + text_under_the_span.len();
        Location {
            source: self.source,
            span: Span::new(
                ByteOffset::from_usize(start).unwrap(),
                ByteOffset::from_usize(end).unwrap(),
            )
            .unwrap(),
        }
    }
}

struct ProjectWithOneSourceFile {
    project: Project,
    file: SourceFileInAProject,
}

impl ProjectWithOneSourceFile {
    fn named(name: &str, text: &str) -> Self {
        let mut builder = ProjectBuilder::new();
        let file = SourceFileInAProject::added_to(&mut builder, name, text);
        Self {
            project: builder.build(),
            file,
        }
    }

    fn location_of(&self, text_before: &str, text_under_the_span: &str) -> Location {
        self.file.location_of(text_before, text_under_the_span)
    }
}

fn location_in_a_source_no_project_holds(source_index: u32) -> Location {
    Location {
        source: SourceId::new(source_index),
        span: Span::new(ByteOffset::new(0), ByteOffset::new(1)).unwrap(),
    }
}

fn location_inside_the_first_character_of(source: SourceId) -> Location {
    Location {
        source,
        span: Span::new(ByteOffset::new(1), ByteOffset::new(2)).unwrap(),
    }
}

fn finding_of_rule(
    rule: &str,
    severity: Severity,
    code: &str,
    at: Location,
    wording: impl Into<DiagnosticWording>,
) -> Diagnostic {
    Diagnostic::new(
        RuleId::new(rule).unwrap(),
        DiagnosticCode::new(code).unwrap(),
        severity,
        at,
        wording,
    )
}

fn finding(
    severity: Severity,
    code: &str,
    at: Location,
    wording: impl Into<DiagnosticWording>,
) -> Diagnostic {
    finding_of_rule("sample-rule", severity, code, at, wording)
}

fn sample_error(at: Location, wording: impl Into<DiagnosticWording>) -> Diagnostic {
    finding(Severity::Error, "sample-error", at, wording)
}

fn complete_report_of(diagnostics: Vec<Diagnostic>) -> AnalysisReport {
    AnalysisReport {
        diagnostics,
        completeness: Completeness::complete(),
        rule_defects: Vec::new(),
    }
}

fn report_options() -> ReportOptions<'static> {
    ReportOptions {
        colors: TerminalColors::Disabled,
        tool_version: TOOL_VERSION_IN_THESE_TESTS,
        hidden_remote_findings: 0,
    }
}

fn rendered_projects(format: ReportFormat, projects: &[ProjectAnalysis<'_>]) -> String {
    render_report(format, projects, report_options()).unwrap()
}

fn rendered_report(format: ReportFormat, project: &Project, analysis: &AnalysisReport) -> String {
    rendered_projects(format, &[ProjectAnalysis { project, analysis }])
}

fn rendered_findings(format: ReportFormat, project: &Project, findings: Vec<Diagnostic>) -> String {
    rendered_report(format, project, &complete_report_of(findings))
}
