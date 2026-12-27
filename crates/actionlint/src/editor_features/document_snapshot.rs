use std::error::Error;
use std::fmt;
use std::path::Path;

use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectBuilderError;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::classify_named_file;

/// One file as it was read, for the features that answer from its text alone. An editor keeps the
/// snapshot until the text changes.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentSnapshot {
    project: Project,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextChangedAfterTheSnapshot {
    pub name: String,
}

impl fmt::Display for TextChangedAfterTheSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "\"{}\" changed after it was read", self.name)
    }
}

impl Error for TextChangedAfterTheSnapshot {}

impl DocumentSnapshot {
    /// `path` decides whether the text is a workflow or an action manifest. The locations in the
    /// answers carry `name`.
    pub fn new(name: &str, path: &Path, text: &str) -> Result<Self, ProjectBuilderError> {
        let segments: Vec<String> = path
            .iter()
            .map(|segment| segment.to_string_lossy().into_owned())
            .collect();
        let repository_path = segments
            .get(segments.len().saturating_sub(3)..)
            .unwrap_or_default()
            .join("/");
        let (kind, role) = classify_named_file(&repository_path);
        let mut builder = ProjectBuilder::new();
        builder.add_document(name, text, kind, role)?;
        Ok(Self {
            project: builder.build(),
        })
    }

    pub fn with_text(&self, text: &str) -> Result<Self, ProjectBuilderError> {
        let document = self.document();
        let mut builder = ProjectBuilder::new();
        builder.add_document(self.source().name(), text, document.kind(), document.role())?;
        Ok(Self {
            project: builder.build(),
        })
    }

    pub fn ensure_text_is(&self, current_text: &str) -> Result<(), TextChangedAfterTheSnapshot> {
        if self.source().text() == current_text {
            Ok(())
        } else {
            Err(TextChangedAfterTheSnapshot {
                name: self.source().name().to_owned(),
            })
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn source(&self) -> &SourceText {
        self.document().source()
    }

    pub(crate) fn document(&self) -> &ProjectDocument {
        &self.project.documents()[0]
    }

    pub(crate) fn line_of(&self, span: Span) -> u32 {
        self.source()
            .line_column(span.start(), ColumnUnit::Utf16CodeUnits)
            .map_or(0, |position| position.one_based_line)
    }
}

#[cfg(test)]
mod tests {
    use actionlint_workflow_documents::model::DocumentKind;

    use super::*;

    #[test]
    fn the_path_decides_the_kind_and_another_text_is_refused() {
        let snapshot_at =
            |path: &str| DocumentSnapshot::new("shown.yml", Path::new(path), "name: a\n").unwrap();
        similar_asserts::assert_eq!(
            actual: [
                "/repository/.github/workflows/action.yml",
                "/repository/setup/action.yml",
                "ci.yml",
            ]
            .map(|path| snapshot_at(path).document().kind()),
            expected: [
                DocumentKind::Workflow,
                DocumentKind::ActionManifest,
                DocumentKind::Workflow,
            ]
        );
        let snapshot = snapshot_at("ci.yml");
        similar_asserts::assert_eq!(actual: snapshot.ensure_text_is("name: a\n"), expected: Ok(()));
        similar_asserts::assert_eq!(
            actual: snapshot
                .ensure_text_is("name: b\n")
                .map_err(|changed| changed.to_string()),
            expected: Err("\"shown.yml\" changed after it was read".to_owned())
        );
    }
}
