use actionlint_diagnostic::{Blocking, Diagnostic, Fix, Location, Severity};
use actionlint_project_model::Project;
use actionlint_source_text::{LineColumn, SourceText};
use actions_rs::{Annotation, AnnotationKind};
use unicode_width::UnicodeWidthStr;

use crate::ProjectAnalysis;
use crate::line_report::NON_BLOCKING_MARK;
use crate::located_text::locate;

/// GitHub's diff view shows a message in a fixed-width font, keeps its line breaks and
/// indentation, and scrolls sideways from about 155 columns on.
///
/// - twelve wordings of one annotation: the workflow ran
///   ([probe file][annotation-wording], [run][annotation-wording-run]). The diff view kept every
///   line break and every leading space, and gave a 190-column line a scrollbar.
///
/// [annotation-wording]: https://github.com/kjanat/action-ref-lab/blob/8f4ef58bc27881963e19bb5eb1a69694a7110667/.github/workflows/probe-annotation-wording.yml
/// [annotation-wording-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48191886103
const WIDEST_MESSAGE_LINE_IN_COLUMNS: usize = 120;

const INDENTATION_OF_A_LISTED_LINE: &str = "  ";

/// GitHub keeps the first 10 errors, the first 10 warnings and the first 10 notices of a step,
/// and at most 50 annotations of a job. It drops the others without a message.
///
/// - one step with 12 warnings, 12 errors and 12 notices, then four steps with 10 warnings each:
///   the workflow ran ([probe file][annotation-count-limits], [run][annotation-count-limits-run]).
///   GitHub stored numbers 01 to 10 of each kind from step 1, the warnings of steps 2 and 3, and
///   nothing from steps 4 and 5: 50 annotations.
///
/// [annotation-count-limits]: https://github.com/kjanat/action-ref-lab/blob/55d0179fc75a01f9e2dfdd0e074ccd1097e091fa/.github/workflows/probe-annotation-count-limits.yml
/// [annotation-count-limits-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48278826144
const MOST_ANNOTATIONS_OF_ONE_KIND_GITHUB_KEEPS_PER_STEP: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

fn message(project: &Project, diagnostic: &Diagnostic) -> String {
    let mut lines: Vec<String> = diagnostic
        .message()
        .lines()
        .flat_map(wrapped_at_word_boundaries)
        .collect();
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

    fn line_github_shows_it_under(&self) -> Option<u32> {
        self.end
            .or(self.start)
            .map(|position| position.one_based_line)
    }

    fn shares_an_annotation_with(&self, other: &Self) -> bool {
        self.level == other.level
            && self.file.is_some()
            && self.file == other.file
            && self.line_github_shows_it_under().is_some()
            && self.line_github_shows_it_under() == other.line_github_shows_it_under()
    }
}

fn line_and_column(position: LineColumn) -> (u32, u32) {
    (position.one_based_line, position.one_based_column)
}

/// GitHub stores an annotation over several lines without its columns and shows it under the
/// last line of the span. `actions-rs` leaves the columns out of such a command.
///
/// - three annotations over lines 2 to 4, with and without `col` and `endColumn`: the workflow ran
///   ([probe file][annotation-columns-on-several-lines],
///   [run][annotation-columns-on-several-lines-run]). All three came back with
///   `start_column: null` and `end_column: null`, and the diff view drew them under line 4.
///
/// [annotation-columns-on-several-lines]: https://github.com/kjanat/action-ref-lab/blob/63702138fc3f12725e21086b83f6cbda316e4671/.github/workflows/probe-annotation-columns-on-several-lines.yml
/// [annotation-columns-on-several-lines-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48191367214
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
        let mut annotation = Annotation::new().title(self.title());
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
                format!(
                    "{}: {}: {}",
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
    for finding in findings {
        let annotation_under_the_same_line = annotations.iter_mut().find(|annotation| {
            annotation
                .findings
                .first()
                .is_some_and(|first| first.shares_an_annotation_with(&finding))
        });
        match annotation_under_the_same_line {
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
            .title(title)
            .command(level.kind(), lines.join("\n"))
    )
}

fn command_lines_of_one_level(
    level: AnnotationLevel,
    annotations: &[AnnotationOfFindings<'_>],
) -> Vec<String> {
    let of_this_level: Vec<&AnnotationOfFindings<'_>> = annotations
        .iter()
        .filter(|annotation| annotation.level() == level)
        .collect();
    if of_this_level.len() <= MOST_ANNOTATIONS_OF_ONE_KIND_GITHUB_KEEPS_PER_STEP {
        return of_this_level
            .iter()
            .map(|annotation| annotation.command_line())
            .collect();
    }
    let (shown, listed) =
        of_this_level.split_at(MOST_ANNOTATIONS_OF_ONE_KIND_GITHUB_KEEPS_PER_STEP - 1);
    shown
        .iter()
        .map(|annotation| annotation.command_line())
        .chain([list_of_findings_without_an_annotation(level, listed)])
        .collect()
}

pub(crate) fn render_github_annotations_report(projects: &[ProjectAnalysis<'_>]) -> String {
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
    ANNOTATION_LEVELS
        .into_iter()
        .flat_map(|level| command_lines_of_one_level(level, &annotations))
        .collect()
}
