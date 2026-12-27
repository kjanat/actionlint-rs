use std::collections::HashMap;
use std::io;

use actionlint_diagnostics::Blocking;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::LineColumn;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_project_model::Project;
use actions_rs::Annotation;
use actions_rs::AnnotationKind;
use unicode_width::UnicodeWidthStr;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::line_report::NON_BLOCKING_MARK;
use crate::report_rendering::located_text::locate;
use crate::report_rendering::located_text::location_label;
use crate::report_rendering::located_text::on_one_line;
use crate::report_rendering::located_text::place_found_inside_with_its_cause;

/// GitHub's diff view shows a message in a fixed-width font, keeps its line breaks and
/// indentation, and scrolls sideways from about 155 columns on.
///
/// For twelve wordings of one annotation, the diff view kept every line break and every leading
/// space, and gave a 190-column line a scrollbar.
const WIDEST_MESSAGE_LINE_IN_COLUMNS: usize = 120;

const INDENTATION_OF_A_LISTED_LINE: &str = "  ";

/// GitHub keeps the first 10 errors, the first 10 warnings and the first 10 notices of a step,
/// and at most 50 annotations of a job. It drops the others without a message.
///
/// For one step with 12 warnings, 12 errors and 12 notices, then four steps with 10 warnings
/// each, GitHub stored numbers 01 to 10 of each kind from step 1, the warnings of steps 2 and 3,
/// and nothing from steps 4 and 5: 50 annotations.
const MOST_ANNOTATIONS_OF_ONE_KIND_GITHUB_KEEPS_PER_STEP: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AnnotationLevel {
    Error,
    Warning,
    Notice,
}

const ANNOTATION_LEVELS: [AnnotationLevel; 3] = [
    AnnotationLevel::Error,
    AnnotationLevel::Warning,
    AnnotationLevel::Notice,
];

impl AnnotationLevel {
    fn of(diagnostic: &Diagnostic) -> Self {
        match (diagnostic.severity(), diagnostic.blocking()) {
            (Severity::Error, Blocking::BlocksTheCheck) => Self::Error,
            (Severity::Error, Blocking::ReportedWithoutBlocking) | (Severity::Warning, _) => {
                Self::Warning
            }
            (Severity::Information, _) => Self::Notice,
        }
    }

    fn kind(self) -> AnnotationKind {
        match self {
            Self::Error => AnnotationKind::Error,
            Self::Warning => AnnotationKind::Warning,
            Self::Notice => AnnotationKind::Notice,
        }
    }

    fn plural_name(self) -> &'static str {
        match self {
            Self::Error => "errors",
            Self::Warning => "warnings",
            Self::Notice => "notices",
        }
    }
}

fn title(diagnostic: &Diagnostic) -> String {
    let rule = diagnostic.rule();
    let code_in_words = diagnostic.code().as_str().replace('-', " ");
    match diagnostic.blocking() {
        Blocking::BlocksTheCheck => format!("{rule}: {code_in_words}"),
        Blocking::ReportedWithoutBlocking => {
            format!("{rule}: {code_in_words} ({NON_BLOCKING_MARK})")
        }
    }
}

/// GitHub lists the annotations of every tool in a run together and names no tool.
fn title_naming_actionlint(title: &str) -> String {
    format!("actionlint ({title})")
}

fn wrapped_at_word_boundaries(line: &str) -> Vec<String> {
    let mut wrapped = Vec::new();
    let mut current = String::new();
    for word in line.split(' ') {
        let width_with_word = current.width() + 1 + word.width();
        if !current.is_empty() && width_with_word > WIDEST_MESSAGE_LINE_IN_COLUMNS {
            wrapped.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    wrapped.push(current);
    wrapped
}

fn fix_lines(fix: &Fix) -> Vec<String> {
    let mut lines = vec![String::new(), format!("fix: {}", fix.title())];
    lines.extend(
        fix.edits()
            .iter()
            .flat_map(|edit| edit.replacement.lines())
            .filter(|line| !line.trim().is_empty())
            .map(|line| format!("{INDENTATION_OF_A_LISTED_LINE}{line}")),
    );
    lines
}

fn message(project: &Project, diagnostic: &Diagnostic) -> String {
    let mut lines: Vec<String> = diagnostic
        .message()
        .lines()
        .flat_map(wrapped_at_word_boundaries)
        .collect();
    if let Some(place) = place_found_inside_with_its_cause(project, diagnostic) {
        lines.extend(wrapped_at_word_boundaries(&format!("found at {place}")));
    }
    if let Some(help) = diagnostic.help() {
        lines.push(String::new());
        lines.extend(wrapped_at_word_boundaries(&format!("help: {help}")));
    }
    lines.extend(diagnostic.fixes().iter().flat_map(fix_lines));
    let reported_through = diagnostic.reported_through();
    if !reported_through.is_empty() {
        lines.push(String::new());
        lines.push("reported through:".to_owned());
        lines.extend(reported_through.iter().map(|location| {
            format!(
                "{INDENTATION_OF_A_LISTED_LINE}{}",
                location_label(project, *location)
            )
        }));
    }
    lines.join("\n")
}

#[derive(PartialEq, Eq, Hash)]
struct LineWithAnAnnotation<'report> {
    level: AnnotationLevel,
    file: &'report str,
    line_github_shows_it_under: u32,
}

struct LocatedFinding<'report> {
    project: &'report Project,
    diagnostic: &'report Diagnostic,
    level: AnnotationLevel,
    file: Option<&'report str>,
    start: Option<LineColumn>,
    end: Option<LineColumn>,
}

impl<'report> LocatedFinding<'report> {
    fn of(project: &'report Project, diagnostic: &'report Diagnostic) -> Self {
        let located = locate(project, diagnostic.origin());
        Self {
            project,
            diagnostic,
            level: AnnotationLevel::of(diagnostic),
            file: located.source.map(SourceText::name),
            start: located.start,
            end: located.end,
        }
    }

    fn line_with_an_annotation(&self) -> Option<LineWithAnAnnotation<'report>> {
        Some(LineWithAnAnnotation {
            level: self.level,
            file: self.file?,
            line_github_shows_it_under: self.end.or(self.start)?.one_based_line,
        })
    }
}

fn line_and_column(position: LineColumn) -> (u32, u32) {
    (position.one_based_line, position.one_based_column)
}

/// GitHub stores an annotation over several lines without its columns and shows it under the
/// last line of the span. `actions-rs` leaves the columns out of such a command.
///
/// Three annotations over lines 2 to 4, with and without `col` and `endColumn`, came back with
/// `start_column: null` and `end_column: null`, and the diff view drew them under line 4.
struct AnnotationOfFindings<'report> {
    findings: Vec<LocatedFinding<'report>>,
}

impl AnnotationOfFindings<'_> {
    fn level(&self) -> AnnotationLevel {
        self.findings
            .first()
            .map_or(AnnotationLevel::Notice, |finding| finding.level)
    }

    fn title(&self) -> String {
        match self.findings.as_slice() {
            [finding] => title(finding.diagnostic),
            findings => format!("{} findings", findings.len()),
        }
    }

    fn message(&self) -> String {
        match self.findings.as_slice() {
            [finding] => message(finding.project, finding.diagnostic),
            findings => findings
                .iter()
                .map(|finding| {
                    vec![
                        title(finding.diagnostic),
                        message(finding.project, finding.diagnostic),
                    ]
                })
                .collect::<Vec<_>>()
                .join(&String::new())
                .join("\n"),
        }
    }

    fn command_line(&self) -> String {
        let mut annotation = Annotation::new().title(title_naming_actionlint(&self.title()));
        if let Some(file) = self.findings.first().and_then(|finding| finding.file) {
            annotation = annotation.file(file);
        }
        let first_start = self
            .findings
            .iter()
            .filter_map(|finding| finding.start)
            .min_by_key(|position| line_and_column(*position));
        let last_end = self
            .findings
            .iter()
            .filter_map(|finding| finding.end)
            .max_by_key(|position| line_and_column(*position));
        if let Some(start) = first_start {
            annotation = annotation
                .line(start.one_based_line)
                .col(start.one_based_column);
        }
        if let Some(end) = last_end {
            annotation = annotation
                .end_line(end.one_based_line)
                .end_column(end.one_based_column);
        }
        format!(
            "{}\n",
            annotation.command(self.level().kind(), self.message())
        )
    }

    fn lines_in_the_list_of_findings_without_an_annotation(&self) -> Vec<String> {
        self.findings
            .iter()
            .map(|finding| {
                let cause = finding
                    .diagnostic
                    .cause()
                    .map_or_else(String::new, |cause| format!(": {}", on_one_line(cause)));
                format!(
                    "{}: {}: {}{cause}",
                    location_label(finding.project, finding.diagnostic.origin()),
                    title(finding.diagnostic),
                    finding.diagnostic.message()
                )
            })
            .collect()
    }
}

fn annotations_of_findings_under_one_line<'report>(
    findings: Vec<LocatedFinding<'report>>,
) -> Vec<AnnotationOfFindings<'report>> {
    let mut annotations: Vec<AnnotationOfFindings<'report>> = Vec::new();
    let mut annotation_of_line: HashMap<LineWithAnAnnotation<'report>, usize> = HashMap::new();
    for finding in findings {
        let new_annotation = annotations.len();
        let annotation = finding
            .line_with_an_annotation()
            .map_or(new_annotation, |line| {
                *annotation_of_line.entry(line).or_insert(new_annotation)
            });
        match annotations.get_mut(annotation) {
            Some(annotation) => annotation.findings.push(finding),
            None => annotations.push(AnnotationOfFindings {
                findings: vec![finding],
            }),
        }
    }
    annotations
}

fn list_of_findings_without_an_annotation(
    level: AnnotationLevel,
    annotations: &[&AnnotationOfFindings<'_>],
) -> String {
    let lines: Vec<String> = annotations
        .iter()
        .flat_map(|annotation| annotation.lines_in_the_list_of_findings_without_an_annotation())
        .collect();
    let title = format!(
        "{} more {} that GitHub shows no annotation for",
        lines.len(),
        level.plural_name()
    );
    format!(
        "{}\n",
        Annotation::new()
            .title(title_naming_actionlint(&title))
            .command(level.kind(), lines.join("\n"))
    )
}

fn write_command_lines_of_one_level(
    level: AnnotationLevel,
    annotations: &[AnnotationOfFindings<'_>],
    output: &mut dyn io::Write,
) -> io::Result<()> {
    let of_this_level: Vec<&AnnotationOfFindings<'_>> = annotations
        .iter()
        .filter(|annotation| annotation.level() == level)
        .collect();
    let (shown, listed) =
        if of_this_level.len() <= MOST_ANNOTATIONS_OF_ONE_KIND_GITHUB_KEEPS_PER_STEP {
            of_this_level.split_at(of_this_level.len())
        } else {
            of_this_level.split_at(MOST_ANNOTATIONS_OF_ONE_KIND_GITHUB_KEEPS_PER_STEP - 1)
        };
    for annotation in shown {
        output.write_all(annotation.command_line().as_bytes())?;
    }
    if !listed.is_empty() {
        output.write_all(list_of_findings_without_an_annotation(level, listed).as_bytes())?;
    }
    Ok(())
}

pub(crate) fn write_github_annotations_report(
    projects: &[ProjectAnalysis<'_>],
    output: &mut dyn io::Write,
) -> io::Result<()> {
    let findings: Vec<LocatedFinding<'_>> = projects
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .diagnostics
                .iter()
                .map(move |diagnostic| LocatedFinding::of(checked.project, diagnostic))
        })
        .collect();
    let annotations = annotations_of_findings_under_one_line(findings);
    for level in ANNOTATION_LEVELS {
        write_command_lines_of_one_level(level, &annotations, output)?;
    }
    Ok(())
}
