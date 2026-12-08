use actionlint_source_text::{ByteOffset, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSourceOrigin {
    CopiedFromSource,
    EscapeSequence,
    LineBreaks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSourceSegment {
    pub text_range: Span,
    pub source: Span,
    pub origin: TextSourceOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextWithSourceMap {
    pub text: String,
    pub source_map: TextSourceMap,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextSourceMap {
    segments: Vec<TextSourceSegment>,
    text_length: ByteOffset,
    source_end: ByteOffset,
}

impl TextSourceMap {
    pub fn new(
        segments: Vec<TextSourceSegment>,
        text_length: ByteOffset,
        source_end: ByteOffset,
    ) -> Self {
        Self {
            segments,
            text_length,
            source_end,
        }
    }

    pub fn segments(&self) -> &[TextSourceSegment] {
        &self.segments
    }

    pub fn text_length(&self) -> ByteOffset {
        self.text_length
    }

    pub fn source_offset_of(&self, text_offset: ByteOffset) -> Option<ByteOffset> {
        if text_offset == self.text_length {
            return Some(self.source_end);
        }
        let index = self
            .segments
            .partition_point(|segment| segment.text_range.end() <= text_offset);
        let segment = self.segments.get(index)?;
        match segment.origin {
            TextSourceOrigin::CopiedFromSource => offset_within(segment, text_offset),
            TextSourceOrigin::EscapeSequence | TextSourceOrigin::LineBreaks => {
                Some(segment.source.start())
            }
        }
    }

    pub fn source_span_of(&self, span_in_text: Span) -> Option<Span> {
        let start = self.source_offset_of(span_in_text.start())?;
        if span_in_text.is_empty() {
            return Some(Span::empty_at(start));
        }
        if span_in_text.end() > self.text_length {
            return None;
        }
        let index = self
            .segments
            .partition_point(|segment| segment.text_range.end() < span_in_text.end());
        let segment = self.segments.get(index)?;
        let end = match segment.origin {
            TextSourceOrigin::CopiedFromSource => offset_within(segment, span_in_text.end())?,
            TextSourceOrigin::EscapeSequence | TextSourceOrigin::LineBreaks => segment.source.end(),
        };
        Span::new(start, end)
    }
}

fn offset_within(segment: &TextSourceSegment, text_offset: ByteOffset) -> Option<ByteOffset> {
    let distance = text_offset
        .to_u32()
        .checked_sub(segment.text_range.start().to_u32())?;
    segment
        .source
        .start()
        .to_u32()
        .checked_add(distance)
        .map(ByteOffset::new)
}
