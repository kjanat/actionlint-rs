use actionlint_diagnostic::{Diagnostic, Location};
use actionlint_project_model::Project;
use actionlint_source_text::{ColumnUnit, LineColumn, SourceText};

pub const REPORT_COLUMN_UNIT: ColumnUnit = ColumnUnit::UnicodeScalarValues;

pub(crate) struct LocatedText<'project> {
    pub source: Option<&'project SourceText>,
    pub start: Option<LineColumn>,
    pub end: Option<LineColumn>,
}

pub(crate) fn locate(project: &Project, location: Location) -> LocatedText<'_> {
    let source = project.source(location.source);
    let position =
        |offset| source.and_then(|source| source.line_column(offset, REPORT_COLUMN_UNIT));
    LocatedText {
        source,
        start: position(location.span.start()),
        end: position(location.span.end()),
    }
}

pub(crate) fn location_label(project: &Project, location: Location) -> String {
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

/// Names the first place of the problem in the called file, and counts the others.
pub(crate) fn label_of_the_place_found_inside(
    project: &Project,
    diagnostic: &Diagnostic,
) -> Option<String> {
    let (first, others) = diagnostic.found_inside().split_first()?;
    let first = location_label(project, *first);
    Some(match others.len() {
        0 => first,
        1 => format!("{first} (and 1 more place)"),
        count => format!("{first} (and {count} more places)"),
    })
}
