use actionlint_diagnostic::{Diagnostic, Severity};
use actionlint_project_model::Project;

use crate::ProjectAnalysis;
use crate::located_text::locate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineSeverityNames {
    Actionlint,
    Gcc,
}

fn severity_name(severity: Severity, names: LineSeverityNames) -> &'static str {
    match (severity, names) {
        (Severity::Error, _) => "error",
        (Severity::Warning, _) => "warning",
        (Severity::Information, LineSeverityNames::Actionlint) => "information",
        (Severity::Information, LineSeverityNames::Gcc) => "note",
    }
}

fn diagnostic_line(project: &Project, diagnostic: &Diagnostic, names: LineSeverityNames) -> String {
    let origin = diagnostic.origin();
    let located = locate(project, origin);
    let file = located.source.map_or_else(
        || format!("<source {}>", origin.source.index()),
        |source| source.name().to_owned(),
    );
    let position = located.start.map_or_else(String::new, |start| {
        format!(":{}:{}", start.one_based_line, start.one_based_column)
    });
    format!(
        "{file}{position}: {}: {} [{}/{}]\n",
        severity_name(diagnostic.severity(), names),
        diagnostic.message(),
        diagnostic.rule(),
        diagnostic.code()
    )
}

pub(crate) fn render_line_report(
    projects: &[ProjectAnalysis<'_>],
    names: LineSeverityNames,
) -> String {
    projects
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .diagnostics
                .iter()
                .map(move |diagnostic| diagnostic_line(checked.project, diagnostic, names))
        })
        .collect()
}
