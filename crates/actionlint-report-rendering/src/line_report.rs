use actionlint_diagnostic::{Blocking, Diagnostic, Severity};
use actionlint_project_model::Project;

use crate::ProjectAnalysis;
use crate::located_text::locate;

pub(crate) const NON_BLOCKING_MARK: &str = "non-blocking";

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

fn severity_label(diagnostic: &Diagnostic, names: LineSeverityNames) -> String {
    match (diagnostic.blocking(), names) {
        (Blocking::BlocksTheCheck, _) => severity_name(diagnostic.severity(), names).to_owned(),
        (Blocking::ReportedWithoutBlocking, LineSeverityNames::Actionlint) => format!(
            "{} ({NON_BLOCKING_MARK})",
            severity_name(diagnostic.severity(), names)
        ),
        (Blocking::ReportedWithoutBlocking, LineSeverityNames::Gcc) => {
            severity_name(diagnostic.severity().min(Severity::Warning), names).to_owned()
        }
    }
}

fn rule_label(diagnostic: &Diagnostic, names: LineSeverityNames) -> String {
    match (diagnostic.blocking(), names) {
        (Blocking::ReportedWithoutBlocking, LineSeverityNames::Gcc) => format!(
            "[{}/{}, {NON_BLOCKING_MARK}]",
            diagnostic.rule(),
            diagnostic.code()
        ),
        (Blocking::BlocksTheCheck, _)
        | (Blocking::ReportedWithoutBlocking, LineSeverityNames::Actionlint) => {
            format!("[{}/{}]", diagnostic.rule(), diagnostic.code())
        }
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
        "{file}{position}: {}: {} {}\n",
        severity_label(diagnostic, names),
        diagnostic.message(),
        rule_label(diagnostic, names)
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
