use std::error::Error;
use std::fmt;

use actionlint_diagnostic::TextEdit;
use actionlint_source_text::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEditFailure {
    SpanOutsideText { span: Span },
    SpanSplitsCharacter { span: Span },
    OverlappingEdits { first: Span, second: Span },
}

impl fmt::Display for TextEditFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SpanOutsideText { span } => write!(
                formatter,
                "edit at bytes {}..{} lies outside the text",
                span.start().to_u32(),
                span.end().to_u32()
            ),
            Self::SpanSplitsCharacter { span } => write!(
                formatter,
                "edit at bytes {}..{} splits a character",
                span.start().to_u32(),
                span.end().to_u32()
            ),
            Self::OverlappingEdits { first, second } => write!(
                formatter,
                "edits at bytes {}..{} and {}..{} overlap",
                first.start().to_u32(),
                first.end().to_u32(),
                second.start().to_u32(),
                second.end().to_u32()
            ),
        }
    }
}

impl Error for TextEditFailure {}

pub fn apply_text_edits(text: &str, edits: &[TextEdit]) -> Result<String, TextEditFailure> {
    let mut ordered: Vec<&TextEdit> = edits.iter().collect();
    ordered.sort_by_key(|edit| edit.location.span);
    let mut result = String::with_capacity(text.len());
    let mut copied_until = 0;
    let mut previous: Option<Span> = None;
    for edit in ordered {
        let span = edit.location.span;
        if let Some(previous) = previous
            && (previous.overlaps(span) || previous.is_empty() && previous == span)
        {
            return Err(TextEditFailure::OverlappingEdits {
                first: previous,
                second: span,
            });
        }
        let (start, end) = (span.start().to_usize(), span.end().to_usize());
        if end > text.len() {
            return Err(TextEditFailure::SpanOutsideText { span });
        }
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return Err(TextEditFailure::SpanSplitsCharacter { span });
        }
        result.push_str(text.get(copied_until..start).unwrap_or_default());
        result.push_str(&edit.replacement);
        copied_until = end;
        previous = Some(span);
    }
    result.push_str(text.get(copied_until..).unwrap_or_default());
    Ok(result)
}
