use actionlint_diagnostic::{Blocking, Diagnostic, Severity};
use actionlint_project_model::Project;

use crate::ProjectAnalysis;
use crate::findings_grouped_by_wording::findings_grouped_by_wording;
use crate::located_text::locate;

pub(crate) const NON_BLOCKING_MARK: &str = "non-blocking";

const HELP_LINE_INDENTATION: &str = "    ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineReportKind {
    Text,
    OneLine,
    Gcc,
}

fn severity_name(severity: Severity, names: LineReportKind) -> &'static str {
    match (severity, names) {
        (Severity::Error, _) => "error",
        (Severity::Warning, _) => "warning",
        (Severity::Information, LineReportKind::Text | LineReportKind::OneLine) => "information",
        (Severity::Information, LineReportKind::Gcc) => "note",
    }
}

fn severity_label(diagnostic: &Diagnostic, names: LineReportKind) -> String {
    match (diagnostic.blocking(), names) {
        (Blocking::BlocksTheCheck, _) => severity_name(diagnostic.severity(), names).to_owned(),
        (Blocking::ReportedWithoutBlocking, LineReportKind::Text | LineReportKind::OneLine) => {
            format!(
                "{} ({NON_BLOCKING_MARK})",
                severity_name(diagnostic.severity(), names)
            )
        }
        (Blocking::ReportedWithoutBlocking, LineReportKind::Gcc) => {
            severity_name(diagnostic.severity().min(Severity::Warning), names).to_owned()
        }
    }
}

fn rule_label(diagnostic: &Diagnostic, names: LineReportKind) -> String {
    match (diagnostic.blocking(), names) {
        (Blocking::ReportedWithoutBlocking, LineReportKind::Gcc) => format!(
            "[{}/{}, {NON_BLOCKING_MARK}]",
            diagnostic.rule(),
            diagnostic.code()
        ),
        (Blocking::BlocksTheCheck, _)
        | (Blocking::ReportedWithoutBlocking, LineReportKind::Text | LineReportKind::OneLine) => {
            format!("[{}/{}]", diagnostic.rule(), diagnostic.code())
        }
    }
}

fn diagnostic_line(
    project: &Project,
    diagnostic: &Diagnostic,
    other_lines: &str,
    names: LineReportKind,
) -> String {
    let origin = diagnostic.origin();
    let located = locate(project, origin);
    let file = located.source.map_or_else(
        || format!("<source {}>", origin.source.index()),
        |source| source.name().to_owned(),
    );
    let position = located.start.map_or_else(String::new, |start| {
        format!(":{}:{}", start.one_based_line, start.one_based_column)
    });
    let severity = severity_label(diagnostic, names);
    let rule = rule_label(diagnostic, names);
    let statement = diagnostic.message();
    match (names, diagnostic.help()) {
        (LineReportKind::OneLine, _) => {
            let statement_on_one_line = statement.lines().collect::<Vec<_>>().join(" ");
            format!("{file}{position}: {severity}: {statement_on_one_line}{other_lines} {rule}\n")
        }
        (LineReportKind::Text | LineReportKind::Gcc, help) => {
            let finding_line =
                format!("{file}{position}: {severity}: {statement}{other_lines} {rule}\n");
            let help_line = match (names, help) {
                (_, None) => String::new(),
                (LineReportKind::Gcc, Some(help)) => format!("{file}{position}: note: {help}\n"),
                (LineReportKind::Text | LineReportKind::OneLine, Some(help)) => {
                    format!("{HELP_LINE_INDENTATION}help: {help}\n")
                }
            };
            finding_line + &help_line
        }
    }
}

pub(crate) fn render_line_report(
    projects: &[ProjectAnalysis<'_>],
    names: LineReportKind,
) -> String {
    projects
        .iter()
        .flat_map(|checked| match names {
            LineReportKind::Text | LineReportKind::OneLine => findings_grouped_by_wording(checked)
                .iter()
                .map(|group| {
                    let other_lines = group.other_lines_suffix();
                    diagnostic_line(checked.project, group.first, &other_lines, names)
                })
                .collect::<Vec<_>>(),
            LineReportKind::Gcc => checked
                .analysis
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic_line(checked.project, diagnostic, "", names))
                .collect(),
        })
        .collect()
}
