use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::apply_text_edits;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::rules::invalid_identifier_wording;
use indoc::formatdoc;

use crate::editor_features::document_snapshot::DocumentSnapshot;
use crate::editor_features::navigation_links::navigation_links;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameTarget {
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
    pub(crate) name: String,
    pub(crate) span_at_cursor: Span,
    pub(crate) spans: Vec<Span>,
}

fn occurrences_at(
    snapshot: &DocumentSnapshot,
    cursor: ByteOffset,
    new_name: Option<&str>,
) -> Result<Option<SymbolOccurrences>, RenameRefusal> {
    let source = snapshot.source();
    let links: Vec<_> = navigation_links(snapshot.project())
        .into_iter()
        .filter(|link| {
            link.reference.source == source.id() && link.declaration.source == source.id()
        })
        .collect();
    let touches = |span: Span| span.start() <= cursor && cursor <= span.end();
    let Some((declaration, span_at_cursor)) = links.iter().find_map(|link| {
        if touches(link.reference.span) {
            Some((link.declaration.span, link.reference.span))
        } else if touches(link.declaration.span) {
            Some((link.declaration.span, link.declaration.span))
        } else {
            None
        }
    }) else {
        return Ok(None);
    };
    let name = written(snapshot, declaration)?;
    let mut spans: Vec<Span> = std::iter::once(declaration)
        .chain(
            links
                .iter()
                .filter(|link| link.declaration.span == declaration)
                .map(|link| link.reference.span),
        )
        .collect();
    spans.sort_by_key(|span| span.start());
    spans.dedup();
    for span in &spans {
        if !written(snapshot, *span)?.eq_ignore_ascii_case(name) {
            return Err(written_otherwise(snapshot, *span));
        }
    }
    if let Some(new_name) = new_name
        && let Some(wording) = invalid_identifier_wording("the new", new_name)
    {
        return Err(wording.into());
    }
    Ok(Some(SymbolOccurrences {
        name: name.to_owned(),
        span_at_cursor,
        spans,
    }))
}

fn written(snapshot: &DocumentSnapshot, span: Span) -> Result<&str, RenameRefusal> {
    snapshot
        .source()
        .slice(span)
        .filter(|text| !text.is_empty() && !text.contains(['"', '\'', '\\', '\n']))
        .ok_or_else(|| written_otherwise(snapshot, span))
}

fn written_otherwise(snapshot: &DocumentSnapshot, span: Span) -> RenameRefusal {
    let line = snapshot.line_of(span);
    DiagnosticWording::stating(format!(
        "the name on line {line} is written with quotes or escapes"
    ))
    .with_help("write it as plain text, then rename again")
    .into()
}

/// The name at the cursor that a navigation link connects, if a rename to some name is possible there.
pub fn rename_target_at(
    snapshot: &DocumentSnapshot,
    cursor: ByteOffset,
) -> Result<Option<RenameTarget>, RenameRefusal> {
    let found = occurrences_at(snapshot, cursor, None)?;
    Ok(found.map(|occurrences| target_of(snapshot.source(), &occurrences)))
}

/// Renames the name at the cursor at its declaration and at every reference. The edits of the answer fit the text
/// of the snapshot.
pub fn rename_at(
    snapshot: &DocumentSnapshot,
    cursor: ByteOffset,
    new_name: &str,
) -> Result<Option<Rename>, RenameRefusal> {
    let Some(occurrences) = occurrences_at(snapshot, cursor, Some(new_name))? else {
        return Ok(None);
    };
    let rename = rename_of(snapshot.source(), &occurrences, new_name)?;
    let renamed = snapshot
        .with_text(&rename.renamed_text)
        .map_err(|error| RenameRefusal::from(DiagnosticWording::stating(error.to_string())))?;
    if meaning(snapshot, &occurrences.spans, 0)
        != meaning(
            &renamed,
            &occurrences.spans,
            new_name.len() as i64 - occurrences.name.len() as i64,
        )
    {
        return Err(DiagnosticWording::stating(format!(
            "renaming \"{}\" to \"{new_name}\" changes what a name in this file refers to",
            occurrences.name
        ))
        .with_help("choose a name that nothing in this file uses yet")
        .into());
    }
    Ok(Some(rename))
}

/// The links and lowering problems of a snapshot, with each offset moved back to where it stood
/// before the edits at `renamed` changed each of their lengths by `growth`.
fn meaning(snapshot: &DocumentSnapshot, renamed: &[Span], growth: i64) -> (Vec<(u32, u32)>, usize) {
    let before = |offset: u32| {
        let edits_before = renamed
            .iter()
            .filter(|span| {
                i64::from(span.end().to_u32()) + growth * i64::from(span_index(renamed, **span))
                    <= i64::from(offset)
            })
            .count();
        (i64::from(offset) - growth * edits_before as i64) as u32
    };
    let source = snapshot.source().id();
    let mut links: Vec<(u32, u32)> = navigation_links(snapshot.project())
        .into_iter()
        .filter(|link| link.reference.source == source && link.declaration.source == source)
        .map(|link| {
            (
                before(link.reference.span.start().to_u32()),
                before(link.declaration.span.start().to_u32()),
            )
        })
        .collect();
    links.sort_unstable();
    (
        links,
        snapshot.document().problems().lowering_problems.len(),
    )
}

fn span_index(spans: &[Span], span: Span) -> u32 {
    spans.iter().take_while(|other| **other != span).count() as u32 + 1
}

fn target_of(source: &SourceText, occurrences: &SymbolOccurrences) -> RenameTarget {
    RenameTarget {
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use actionlint_diagnostics::source_text::SourceId;
    use indoc::indoc;

    use super::*;

    const PATH: &str = ".github/workflows/ci.yml";

    const WORKFLOW: &str = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: version
                run: echo "value=1" >> "$GITHUB_OUTPUT"
              - run: echo "${{ steps.version.outputs.value }}"
          publish:
            needs: build
            runs-on: ubuntu-latest
            steps:
              - run: echo "${{ needs.build.result }} ${{ needs.release.result }}"
    "#};

    fn renamed(cursor_after: &str, new_name: &str) -> Result<Option<String>, String> {
        let snapshot = DocumentSnapshot::new(PATH, Path::new(PATH), WORKFLOW).unwrap();
        let cursor = WORKFLOW.find(cursor_after).unwrap() + cursor_after.len();
        rename_at(&snapshot, ByteOffset::from_usize(cursor).unwrap(), new_name)
            .map(|rename| rename.map(|rename| rename.renamed_text))
            .map_err(|refusal| refusal.statement().to_owned())
    }

    #[test]
    fn a_step_id_and_a_job_id_are_renamed_at_every_link_and_a_change_of_meaning_is_refused() {
        similar_asserts::assert_eq!(
            actual: [
                renamed("- id: ver", "read"),
                renamed("needs: bu", "compile"),
                renamed("needs: bu", "publish"),
                renamed("needs: bu", "release"),
                renamed("on: pu", "pull"),
            ],
            expected: [
                Ok(Some(WORKFLOW.replace("id: version", "id: read").replace("steps.version", "steps.read"))),
                Ok(Some(WORKFLOW.replace("build", "compile"))),
                Err("renaming \"build\" to \"publish\" changes what a name in this file refers to".to_owned()),
                Err("renaming \"build\" to \"release\" changes what a name in this file refers to".to_owned()),
                Ok(None),
            ]
        );
    }

    #[test]
    fn edits_that_overlap_split_a_character_or_leave_the_text_are_refused() {
        let source = SourceText::new(SourceId::new(3), "ci.yml", "é A").unwrap();
        let span = |start, end| Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap();
        let answer = |spans: &[Span]| {
            rename_of(
                &source,
                &SymbolOccurrences {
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
