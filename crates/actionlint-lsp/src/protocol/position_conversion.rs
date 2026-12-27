use actionlint_diagnostics::serialized_findings::SerializedPosition;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::LineColumn;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use lsp_types::Position;
use lsp_types::Range;

pub const LANGUAGE_SERVER_COLUMN_UNIT: ColumnUnit = ColumnUnit::Utf16CodeUnits;

/// A serialised position counts from one. LSP 3.17 "Position" counts from zero.
pub(crate) fn lsp_position_of_serialized_position(position: SerializedPosition) -> Position {
    Position {
        line: position.line - 1,
        character: position.column - 1,
    }
}

fn lsp_position(source: &SourceText, offset: ByteOffset) -> Option<Position> {
    let position = source.line_column(offset, LANGUAGE_SERVER_COLUMN_UNIT)?;
    Some(lsp_position_of_serialized_position(position.into()))
}

pub fn lsp_range(source: &SourceText, span: Span) -> Option<Range> {
    Some(Range {
        start: lsp_position(source, span.start())?,
        end: lsp_position(source, span.end())?,
    })
}

fn line_end_column(source: &SourceText, line_span: Span) -> Option<u32> {
    source
        .line_column(line_span.end(), LANGUAGE_SERVER_COLUMN_UNIT)
        .map(|position| position.one_based_column)
}

/// LSP 3.17 "Position": a character past the line length defaults back to the line length.
pub fn byte_offset_at(source: &SourceText, position: Position) -> Option<ByteOffset> {
    let one_based_line = position.line.checked_add(1)?;
    let Some(line_span) = source.line_span(one_based_line) else {
        return Some(source.end_offset());
    };
    let line_end = line_end_column(source, line_span)?;
    let mut one_based_column = position.character.checked_add(1)?.min(line_end);
    loop {
        let candidate = LineColumn {
            one_based_line,
            one_based_column,
        };
        if let Some(offset) = source.offset_at(candidate, LANGUAGE_SERVER_COLUMN_UNIT) {
            return Some(offset);
        }
        one_based_column = one_based_column.checked_sub(1)?;
    }
}

pub fn byte_span_of(source: &SourceText, range: Range) -> Option<Span> {
    Span::new(
        byte_offset_at(source, range.start)?,
        byte_offset_at(source, range.end)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_diagnostics::source_text::SourceId;
    use indoc::indoc;

    fn source(text: &str) -> SourceText {
        SourceText::new(SourceId::new(0), "workflow.yml", text).unwrap()
    }

    fn position(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    #[test]
    fn columns_count_utf16_code_units_from_zero() {
        let text = source(indoc! {r#"
            ab
            é😀x
        "#});
        let offset_of_x = ByteOffset::new(3 + 2 + 4);
        similar_asserts::assert_eq!(actual: lsp_position(&text, offset_of_x), expected: Some(position(1, 3)));
        similar_asserts::assert_eq!(actual: byte_offset_at(&text, position(1, 3)), expected: Some(offset_of_x));
        similar_asserts::assert_eq!(
            actual: lsp_range(&text, Span::new(ByteOffset::new(3), offset_of_x).unwrap()),
            expected: Some(Range {
                start: position(1, 0),
                end: position(1, 3)
            })
        );
        similar_asserts::assert_eq!(actual: lsp_position(&text, ByteOffset::new(4)), expected: None);
    }

    #[test]
    fn positions_past_a_line_or_inside_a_surrogate_pair_move_back_to_a_boundary() {
        let text = source(indoc! {r#"
            a😀
            b"#});
        similar_asserts::assert_eq!(
            actual: byte_offset_at(&text, position(0, 99)),
            expected: Some(ByteOffset::new(5))
        );
        similar_asserts::assert_eq!(
            actual: byte_offset_at(&text, position(0, 2)),
            expected: Some(ByteOffset::new(1))
        );
        similar_asserts::assert_eq!(
            actual: byte_offset_at(&text, position(7, 0)),
            expected: Some(ByteOffset::new(7))
        );
        similar_asserts::assert_eq!(
            actual: byte_span_of(
                &text,
                Range {
                    start: position(0, 1),
                    end: position(1, 1)
                }
            ),
            expected: Some(Span::new(ByteOffset::new(1), ByteOffset::new(7)).unwrap())
        );
        similar_asserts::assert_eq!(
            actual: byte_span_of(
                &text,
                Range {
                    start: position(1, 1),
                    end: position(0, 0)
                }
            ),
            expected: None
        );
    }
}
