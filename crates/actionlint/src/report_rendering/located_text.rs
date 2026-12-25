use actionlint_diagnostic::Location;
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
