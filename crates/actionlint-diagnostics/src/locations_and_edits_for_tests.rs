use actionlint_source_text::ByteOffset;
use actionlint_source_text::SourceId;
use actionlint_source_text::Span;

use crate::Location;
use crate::TextEdit;

pub(crate) fn location(source: u32, start: u32, end: u32) -> Location {
    Location {
        source: SourceId::new(source),
        span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
    }
}

pub(crate) fn edit(source: u32, start: u32, end: u32) -> TextEdit {
    TextEdit {
        location: location(source, start, end),
        replacement: "x".to_owned(),
    }
}
