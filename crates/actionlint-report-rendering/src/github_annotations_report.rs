use actionlint_diagnostic::{Blocking, Diagnostic, Severity};
use actionlint_project_model::Project;

use crate::ProjectAnalysis;
use crate::line_report::NON_BLOCKING_MARK;
use crate::located_text::locate;

// The escapes follow escapeData and escapeProperty in https://github.com/actions/toolkit/blob/main/packages/core/src/command.ts.
fn escape_data(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn escape_property(text: &str) -> String {
    escape_data(text).replace(':', "%3A").replace(',', "%2C")
}

fn command_name(diagnostic: &Diagnostic) -> &'static str {
    match (diagnostic.severity(), diagnostic.blocking()) {
        (Severity::Error, Blocking::BlocksTheCheck) => "error",
        (Severity::Error, Blocking::ReportedWithoutBlocking) | (Severity::Warning, _) => "warning",
        (Severity::Information, _) => "notice",
    }
}

fn title(diagnostic: &Diagnostic) -> String {
    match diagnostic.blocking() {
        Blocking::BlocksTheCheck => format!("{}/{}", diagnostic.rule(), diagnostic.code()),
        Blocking::ReportedWithoutBlocking => format!(
            "{}/{} ({NON_BLOCKING_MARK})",
            diagnostic.rule(),
            diagnostic.code()
        ),
    }
}

fn annotation(project: &Project, diagnostic: &Diagnostic) -> String {
    let located = locate(project, diagnostic.origin());
    let mut properties = Vec::new();
    if let Some(source) = located.source {
        properties.push(format!("file={}", escape_property(source.name())));
    }
    if let Some(start) = located.start {
        properties.push(format!("line={}", start.one_based_line));
        properties.push(format!("col={}", start.one_based_column));
    }
    if let Some(end) = located.end {
        properties.push(format!("endLine={}", end.one_based_line));
        properties.push(format!("endColumn={}", end.one_based_column));
    }
    properties.push(format!("title={}", escape_property(&title(diagnostic))));
    format!(
        "::{} {}::{}\n",
        command_name(diagnostic),
        properties.join(","),
        escape_data(diagnostic.message())
    )
}

pub(crate) fn render_github_annotations_report(projects: &[ProjectAnalysis<'_>]) -> String {
    projects
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .diagnostics
                .iter()
                .map(move |diagnostic| annotation(checked.project, diagnostic))
        })
        .collect()
}
