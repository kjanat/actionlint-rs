use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::apply_text_edits;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use indoc::formatdoc;

use crate::editor_features::document_snapshot::DocumentSnapshot;
use crate::editor_features::environment_variable_rename::environment_variable_occurrences_at;
use crate::editor_features::job_id_rename::job_id_occurrences_at;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenamedSymbol {
    EnvironmentVariable,
    JobId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameTarget {
    pub symbol: RenamedSymbol,
    pub name: String,
    pub location: Location,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub target: RenameTarget,
    pub fix: Fix,
    pub renamed_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRefusal {
    wording: DiagnosticWording,
}

impl RenameRefusal {
    pub fn statement(&self) -> &str {
        self.wording.statement()
    }

    pub fn help(&self) -> Option<&str> {
        self.wording.help()
    }

    pub fn message(&self) -> String {
        let statement = self.statement();
        match self.help() {
            Some(help) => formatdoc! {r#"
                {statement}

                help: {help}"#},
            None => statement.to_owned(),
        }
    }
}

impl From<DiagnosticWording> for RenameRefusal {
    fn from(wording: DiagnosticWording) -> Self {
        Self { wording }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SymbolOccurrences {
    pub(crate) symbol: RenamedSymbol,
    pub(crate) name: String,
    pub(crate) span_at_cursor: Span,
    pub(crate) spans: Vec<Span>,
}

fn occurrences_at(
    snapshot: &DocumentSnapshot,
    cursor: ByteOffset,
    new_name: Option<&str>,
) -> Result<Option<SymbolOccurrences>, RenameRefusal> {
    let graph_and_expressions = CallGraphAndTypedExpressions::new(snapshot.project());
    if let Some(job) = job_id_occurrences_at(snapshot, &graph_and_expressions, cursor, new_name)? {
        return Ok(Some(job));
    }
    environment_variable_occurrences_at(
        snapshot.document(),
        &graph_and_expressions,
        cursor,
        new_name,
    )
}

/// The environment variable or job ID at the cursor, if a rename to some name is possible there.
pub fn rename_target_at(
    snapshot: &DocumentSnapshot,
    cursor: ByteOffset,
) -> Result<Option<RenameTarget>, RenameRefusal> {
    let found = occurrences_at(snapshot, cursor, None)?;
    Ok(found.map(|occurrences| target_of(snapshot.source(), &occurrences)))
}

/// Renames the environment variable or job ID at the cursor. The edits of the answer fit the text
/// of the snapshot.
pub fn rename_at(
    snapshot: &DocumentSnapshot,
    cursor: ByteOffset,
    new_name: &str,
) -> Result<Option<Rename>, RenameRefusal> {
    occurrences_at(snapshot, cursor, Some(new_name))?
        .map(|occurrences| rename_of(snapshot.source(), &occurrences, new_name))
        .transpose()
}

fn target_of(source: &SourceText, occurrences: &SymbolOccurrences) -> RenameTarget {
    RenameTarget {
        symbol: occurrences.symbol,
        name: occurrences.name.clone(),
        location: Location {
            source: source.id(),
            span: occurrences.span_at_cursor,
        },
    }
}

fn rename_of(
    source: &SourceText,
    occurrences: &SymbolOccurrences,
    new_name: &str,
) -> Result<Rename, RenameRefusal> {
    let invalid_edits = |problem: String| {
        RenameRefusal::from(DiagnosticWording::stating(format!(
            "the edits of the rename are invalid: {problem}"
        )))
    };
    let edits = occurrences
        .spans
        .iter()
        .map(|span| TextEdit {
            location: Location {
                source: source.id(),
                span: *span,
            },
            replacement: new_name.to_owned(),
        })
        .collect();
    let fix = Fix::new(
        format!("Rename \"{}\" to \"{new_name}\"", occurrences.name),
        FixApplicability::NeedsReview,
        edits,
    )
    .map_err(|problem| invalid_edits(problem.to_string()))?;
    let renamed_text = apply_text_edits(source.text(), fix.edits())
        .map_err(|problem| invalid_edits(problem.to_string()))?;
    Ok(Rename {
        target: target_of(source, occurrences),
        fix,
        renamed_text,
    })
}

/// The span of a name inside the quotes of its scalar. `None` where the source writes the name in
/// another form, such as with YAML escapes.
pub(crate) fn name_span_in_source(source: &SourceText, span: Span, name: &str) -> Option<Span> {
    let text = source.slice(span)?;
    if text == name {
        return Some(span);
    }
    let quoted = ['\'', '"'].iter().any(|quote| {
        text.strip_prefix(*quote)
            .and_then(|rest| rest.strip_suffix(*quote))
            == Some(name)
    });
    let inner_start = span.start().to_u32() + 1;
    quoted
        .then(|| {
            Span::new(
                ByteOffset::new(inner_start),
                ByteOffset::new(inner_start + span.len() - 2),
            )
        })
        .flatten()
}

#[cfg(test)]
mod tests {
    use actionlint_diagnostics::source_text::SourceId;

    use super::*;

    #[test]
    fn edits_that_overlap_split_a_character_or_leave_the_text_are_refused() {
        let source = SourceText::new(SourceId::new(3), "ci.yml", "é A").unwrap();
        let span = |start, end| Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap();
        let answer = |spans: &[Span]| {
            rename_of(
                &source,
                &SymbolOccurrences {
                    symbol: RenamedSymbol::EnvironmentVariable,
                    name: "A".to_owned(),
                    span_at_cursor: span(3, 4),
                    spans: spans.to_vec(),
                },
                "B",
            )
            .map(|rename| (rename.fix.title().to_owned(), rename.renamed_text))
            .map_err(|refusal| refusal.message())
        };
        let invalid =
            |problem: &str| Err(format!("the edits of the rename are invalid: {problem}"));
        similar_asserts::assert_eq!(
            actual: [
                answer(&[span(3, 4)]),
                answer(&[span(0, 3), span(2, 4)]),
                answer(&[span(1, 2)]),
                answer(&[span(3, 9)]),
            ],
            expected: [
                Ok(("Rename \"A\" to \"B\"".to_owned(), "é B".to_owned())),
                invalid("edits at bytes 0..3 and 2..4 of source 3 overlap"),
                invalid("edit at bytes 1..2 splits a character"),
                invalid("edit at bytes 3..9 lies outside the text"),
            ]
        );
    }
}
