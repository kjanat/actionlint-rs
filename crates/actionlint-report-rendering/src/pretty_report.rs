use actionlint_diagnostic::{
    Blocking, IncompletenessNote, LifecyclePolicyEnforcement, LifecycleReport, Location, RuleId,
    Severity,
};
use actionlint_project_model::Project;
use actionlint_rule_analysis::rule_defects::{PanicPayload, RuleDefect};
use actionlint_source_text::{SourceText, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::ProjectAnalysis;
use crate::findings_grouped_by_wording::{FindingsWithTheSameWording, findings_grouped_by_wording};
use crate::line_report::NON_BLOCKING_MARK;
use crate::located_text::locate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalColors {
    Enabled,
    Disabled,
}

#[derive(Debug, Clone, Copy)]
enum Style {
    Bold,
    Error,
    Warning,
    Information,
    Gutter,
    Dimmed,
}

impl Style {
    fn escape_sequence(self) -> &'static str {
        match self {
            Self::Bold => "\x1b[1m",
            Self::Error => "\x1b[1;31m",
            Self::Warning => "\x1b[1;33m",
            Self::Information => "\x1b[1;36m",
            Self::Gutter => "\x1b[1;34m",
            Self::Dimmed => "\x1b[2m",
        }
    }

    fn of_severity(severity: Severity) -> Self {
        match severity {
            Severity::Error => Self::Error,
            Severity::Warning => Self::Warning,
            Severity::Information => Self::Information,
        }
    }
}

const RESET: &str = "\x1b[0m";

impl TerminalColors {
    fn paint(self, style: Style, text: &str) -> String {
        match self {
            Self::Enabled => format!("{}{text}{RESET}", style.escape_sequence()),
            Self::Disabled => text.to_owned(),
        }
    }
}

fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "information",
    }
}

fn location_label(project: &Project, location: Location) -> String {
    let located = locate(project, location);
    let file = located.source.map_or_else(
        || format!("<source {}>", location.source.index()),
        |source| source.name().to_owned(),
    );
    match located.start {
        Some(start) => format!("{file}:{}:{}", start.one_based_line, start.one_based_column),
        None => file,
    }
}

struct SourceExcerpt<'source> {
    line_number: u32,
    line_text: &'source str,
    caret_prefix: String,
    caret_count: usize,
}

fn source_excerpt(source: &SourceText, span: Span) -> Option<SourceExcerpt<'_>> {
    let start = source.line_column(span.start(), crate::REPORT_COLUMN_UNIT)?;
    let line_span = source.line_span(start.one_based_line)?;
    let line_text = source.slice(line_span)?;
    let highlight_start = span.start().to_usize() - line_span.start().to_usize();
    let highlight_end = span.end().min(line_span.end()).to_usize() - line_span.start().to_usize();
    let before = line_text.get(..highlight_start)?;
    let highlighted = line_text.get(highlight_start..highlight_end.max(highlight_start))?;
    let caret_prefix = before
        .chars()
        .map(|character| match character {
            '\t' => "\t".to_owned(),
            other => " ".repeat(other.width().unwrap_or(0)),
        })
        .collect();
    Some(SourceExcerpt {
        line_number: start.one_based_line,
        line_text,
        caret_prefix,
        caret_count: highlighted.width().max(1),
    })
}

fn diagnostic_lines(
    project: &Project,
    group: &FindingsWithTheSameWording<'_>,
    colors: TerminalColors,
) -> Vec<String> {
    let diagnostic = group.first;
    let severity_style = Style::of_severity(diagnostic.severity());
    let origin = diagnostic.origin();
    let blocking_mark = match diagnostic.blocking() {
        Blocking::BlocksTheCheck => String::new(),
        Blocking::ReportedWithoutBlocking => format!(
            " {}",
            colors.paint(Style::Dimmed, &format!("({NON_BLOCKING_MARK})"))
        ),
    };
    let mut lines = vec![format!(
        "{}: {}{blocking_mark}: {}{} {}",
        colors.paint(Style::Bold, &location_label(project, origin)),
        colors.paint(severity_style, severity_name(diagnostic.severity())),
        diagnostic.message(),
        group.other_lines_suffix(),
        colors.paint(
            Style::Dimmed,
            &format!("[{}/{}]", diagnostic.rule(), diagnostic.code())
        ),
    )];
    let excerpt = project
        .source(origin.source)
        .and_then(|source| source_excerpt(source, origin.span));
    let gutter_width = excerpt
        .as_ref()
        .map_or(0, |excerpt| excerpt.line_number.to_string().len());
    if let Some(excerpt) = &excerpt {
        let blank_gutter = colors.paint(Style::Gutter, &format!("{} |", " ".repeat(gutter_width)));
        lines.push(blank_gutter.clone());
        lines.push(format!(
            "{} {}",
            colors.paint(Style::Gutter, &format!("{} |", excerpt.line_number)),
            excerpt.line_text
        ));
        lines.push(format!(
            "{blank_gutter} {}{}",
            excerpt.caret_prefix,
            colors.paint(severity_style, &"^".repeat(excerpt.caret_count))
        ));
    }
    lines.extend(diagnostic.reported_through().iter().map(|location| {
        format!(
            "{} = reported through {}",
            " ".repeat(gutter_width),
            location_label(project, *location)
        )
    }));
    lines.extend(
        diagnostic
            .help()
            .map(|help| format!("{} = help: {help}", " ".repeat(gutter_width))),
    );
    if let Some(lifecycle) = diagnostic.lifecycle() {
        lines.extend(
            lifecycle_lines(lifecycle)
                .into_iter()
                .map(|line| format!("{} = {line}", " ".repeat(gutter_width))),
        );
    }
    lines.push(String::new());
    lines
}

/// The lines follow the lifecycle lines of a Go pretty report.
///
/// - [`pretty.go`, lines 63 to 85][go-lines]
///
/// [go-lines]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/output/pretty.go#L63-L85
fn lifecycle_lines(lifecycle: &LifecycleReport) -> Vec<String> {
    let mut event = format!("lifecycle: {}", lifecycle.event);
    if let Some(effective_on) = &lifecycle.effective_on {
        event.push_str(&format!(" on {effective_on}"));
    }
    if !lifecycle.source.is_empty() {
        event.push_str(&format!(" ({})", lifecycle.source));
    }
    std::iter::once(event)
        .chain(lifecycle.policies.iter().map(|policy| {
            let status = match policy.enforcement {
                LifecyclePolicyEnforcement::Optional => "optional",
                LifecyclePolicyEnforcement::Required => "required",
            };
            let mut line = format!(
                "policy: {} ({status}), starts {}",
                policy.id, policy.starts_on
            );
            if !policy.origin.is_empty() {
                line.push_str(&format!(", from {}", policy.origin));
            }
            line
        }))
        .collect()
}

pub(crate) fn rule_defect_sentence(defect: &RuleDefect) -> String {
    match defect {
        RuleDefect::UndeclaredCode { rule, code } => {
            format!("rule {rule} reported code {code}, which it does not declare")
        }
        RuleDefect::InvalidFix { rule, defect } => {
            format!("rule {rule} proposed an invalid fix: {defect}")
        }
        RuleDefect::Panicked {
            rule,
            payload: PanicPayload::Text(message),
        } => format!("rule {rule} panicked: {message}"),
        RuleDefect::Panicked {
            rule,
            payload: PanicPayload::NotText,
        } => format!("rule {rule} panicked"),
    }
}

pub(crate) fn rule_of_defect(defect: &RuleDefect) -> &RuleId {
    match defect {
        RuleDefect::UndeclaredCode { rule, .. }
        | RuleDefect::InvalidFix { rule, .. }
        | RuleDefect::Panicked { rule, .. } => rule,
    }
}

fn rule_defect_line(defect: &RuleDefect, colors: TerminalColors) -> String {
    format!(
        "{}: {}",
        colors.paint(Style::Error, "rule defect"),
        rule_defect_sentence(defect)
    )
}

pub fn render_pretty_report(projects: &[ProjectAnalysis<'_>], colors: TerminalColors) -> String {
    let lines: Vec<String> = projects
        .iter()
        .flat_map(|checked| {
            findings_grouped_by_wording(checked)
                .iter()
                .flat_map(|group| diagnostic_lines(checked.project, group, colors))
                .collect::<Vec<_>>()
        })
        .collect();
    newline_terminated(lines)
}

fn rule_defect_lines(checked: &ProjectAnalysis<'_>, colors: TerminalColors) -> Vec<String> {
    checked
        .analysis
        .rule_defects
        .iter()
        .map(|defect| rule_defect_line(defect, colors))
        .collect()
}

fn incompleteness_note_lines(checked: &ProjectAnalysis<'_>, colors: TerminalColors) -> Vec<String> {
    checked
        .analysis
        .completeness
        .notes()
        .iter()
        .map(|note| {
            let locations = match note {
                IncompletenessNote::Reason { locations, .. }
                | IncompletenessNote::Unevaluated { locations, .. } => *locations,
            };
            let places: Vec<String> = locations
                .iter()
                .map(|location| location_label(checked.project, *location))
                .collect();
            let at_places = if places.is_empty() {
                String::new()
            } else {
                format!(" (at {})", places.join(", "))
            };
            format!(
                "{}: the analysis is incomplete: {note}{at_places}",
                colors.paint(Style::Information, "note")
            )
        })
        .collect()
}

fn newline_terminated(lines: Vec<String>) -> String {
    lines
        .into_iter()
        .map(|mut line| {
            line.push('\n');
            line
        })
        .collect()
}

pub fn render_rule_defect_lines(
    projects: &[ProjectAnalysis<'_>],
    colors: TerminalColors,
) -> String {
    newline_terminated(
        projects
            .iter()
            .flat_map(|checked| rule_defect_lines(checked, colors))
            .collect(),
    )
}

pub fn render_incompleteness_note_lines(
    projects: &[ProjectAnalysis<'_>],
    colors: TerminalColors,
) -> String {
    newline_terminated(
        projects
            .iter()
            .flat_map(|checked| incompleteness_note_lines(checked, colors))
            .collect(),
    )
}
