use actionlint_source_text::{ByteOffset, Span};

pub(crate) fn byte_offset(index: usize) -> ByteOffset {
    ByteOffset::from_usize(index).unwrap_or(ByteOffset::new(u32::MAX))
}

pub(crate) fn span_between(start: usize, end: usize) -> Span {
    Span::new(byte_offset(start), byte_offset(end)).unwrap_or(Span::empty_at(byte_offset(start)))
}

pub(crate) fn empty_span_at(index: usize) -> Span {
    Span::empty_at(byte_offset(index))
}

pub(crate) fn one_based_line(zero_based_line: usize) -> u32 {
    u32::try_from(zero_based_line.saturating_add(1)).unwrap_or(u32::MAX)
}
