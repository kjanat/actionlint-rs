use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::Severity;
use actionlint_semantic::Project;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::grouping::group_findings_by_wording;
use crate::report_rendering::located_text::callee_place_with_cause;
use crate::report_rendering::located_text::locate;
use crate::report_rendering::located_text::location_label;
use crate::report_rendering::located_text::on_one_line;
use crate::severity_name::severity_name;

const HELP_LINE_INDENTATION: &str = "    ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineReportKind {
    Text,
    OneLine,
    Gcc,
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
    let severity = match (names, diagnostic.severity()) {
        (LineReportKind::Gcc, Severity::Information) => "note",
        (_, severity) => severity_name(severity),
    };
    let rule = format!("[{}/{}]", diagnostic.rule(), diagnostic.code());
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
