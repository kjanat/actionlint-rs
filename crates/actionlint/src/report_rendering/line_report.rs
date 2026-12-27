use actionlint_diagnostics::Severity;
use actionlint_linter::report::Finding;
use actionlint_semantic::Project;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::grouping::group_findings_by_wording;
use crate::report_rendering::located_text::callee_place_with_cause;
use crate::report_rendering::located_text::locate;
use crate::report_rendering::located_text::location_label;
use crate::report_rendering::located_text::on_one_line;
use crate::severity_name::severity_name;

pub(crate) const NON_BLOCKING_MARK: &str = "non-blocking";

const HELP_LINE_INDENTATION: &str = "    ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineReportKind {
    Text,
    OneLine,
    Gcc,
}

fn gcc_severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error | Severity::Warning => severity_name(severity),
        Severity::Information => "note",
    }
}

fn severity_label(diagnostic: &Finding, names: LineReportKind) -> String {
    match (diagnostic.can_fail_check(), names) {
        (true, LineReportKind::Text | LineReportKind::OneLine) => {
            severity_name(diagnostic.severity()).to_owned()
        }
        (true, LineReportKind::Gcc) => gcc_severity_name(diagnostic.severity()).to_owned(),
        (false, LineReportKind::Text | LineReportKind::OneLine) => {
            format!(
                "{} ({NON_BLOCKING_MARK})",
                severity_name(diagnostic.severity())
            )
        }
        (false, LineReportKind::Gcc) => {
            gcc_severity_name(diagnostic.severity().min(Severity::Warning)).to_owned()
        }
    }
}

fn rule_label(diagnostic: &Finding, names: LineReportKind) -> String {
    match (diagnostic.can_fail_check(), names) {
        (false, LineReportKind::Gcc) => format!(
            "[{}/{}, {NON_BLOCKING_MARK}]",
            diagnostic.rule(),
            diagnostic.code()
        ),
        (true, _) | (false, LineReportKind::Text | LineReportKind::OneLine) => {
            format!("[{}/{}]", diagnostic.rule(), diagnostic.code())
        }
    }
}

fn diagnostic_line(
    project: &Project,
    diagnostic: &Finding,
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
    let statement = match names {
        LineReportKind::Text => diagnostic.message().to_owned(),
        LineReportKind::OneLine | LineReportKind::Gcc => on_one_line(diagnostic.message()),
    };
    let found_at = callee_place_with_cause(project, diagnostic);
    let (place_on_the_finding_line, place_line) =
        match (names, found_at, diagnostic.found_inside().first()) {
            (LineReportKind::OneLine, Some(place), _) => {
                (format!(", found at {place}"), String::new())
            }
            (LineReportKind::Text, Some(place), _) => (
                String::new(),
                format!("{HELP_LINE_INDENTATION}found at {place}\n"),
            ),
            (LineReportKind::Gcc, _, Some(place)) => (
                String::new(),
                format!(
                    "{}: note: {}\n",
                    location_label(project, *place),
                    diagnostic
                        .cause()
                        .map_or_else(|| "the problem stands here".to_owned(), on_one_line)
                ),
            ),
            (_, None, _) | (LineReportKind::Gcc, _, None) => (String::new(), String::new()),
        };
    let finding_line = format!(
        "{file}{position}: {severity}: {statement}{place_on_the_finding_line}{other_lines} {rule}\n"
    );
    let help_line = match (names, diagnostic.help()) {
        (LineReportKind::OneLine, _) | (_, None) => String::new(),
        (LineReportKind::Gcc, Some(help)) => {
            format!("{file}{position}: note: {}\n", on_one_line(help))
        }
        (LineReportKind::Text, Some(help)) => format!("{HELP_LINE_INDENTATION}help: {help}\n"),
    };
    finding_line + &place_line + &help_line
}

pub(crate) fn render_line_report(
    projects: &[ProjectAnalysis<'_>],
    names: LineReportKind,
) -> String {
    projects
        .iter()
        .flat_map(|checked| match names {
            LineReportKind::Text | LineReportKind::OneLine => group_findings_by_wording(checked)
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
