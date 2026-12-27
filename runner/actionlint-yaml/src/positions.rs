use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;

pub(crate) fn empty_span_at(index: usize) -> Span {
    Span::empty_at(ByteOffset::from_usize_saturating(index))
}

pub(crate) fn one_based_line(zero_based_line: usize) -> u32 {
    u32::try_from(zero_based_line.saturating_add(1)).unwrap_or(u32::MAX)
}
