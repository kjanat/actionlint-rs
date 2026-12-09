use actionlint_diagnostic::{Blocking, Diagnostic, Fix, Location, Severity};
use actionlint_project_model::Project;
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

fn annotation_kind(diagnostic: &Diagnostic) -> AnnotationKind {
    match (diagnostic.severity(), diagnostic.blocking()) {
        (Severity::Error, Blocking::BlocksTheCheck) => AnnotationKind::Error,
        (Severity::Error, Blocking::ReportedWithoutBlocking) | (Severity::Warning, _) => {
            AnnotationKind::Warning
        }
        (Severity::Information, _) => AnnotationKind::Notice,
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
fn annotation(project: &Project, diagnostic: &Diagnostic) -> String {
    let located = locate(project, diagnostic.origin());
    let mut annotation = Annotation::new().title(title(diagnostic));
    if let Some(source) = located.source {
        annotation = annotation.file(source.name());
    }
    if let Some(start) = located.start {
        annotation = annotation
            .line(start.one_based_line)
            .col(start.one_based_column);
    }
    if let Some(end) = located.end {
        annotation = annotation
            .end_line(end.one_based_line)
            .end_column(end.one_based_column);
    }
    format!(
        "{}\n",
        annotation.command(annotation_kind(diagnostic), message(project, diagnostic))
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
