use std::ops::Range;

use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_diagnostics::source_text::positions_between;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarSourceSegmentOrigin {
    CopiedFromSource,
    EscapeSequence,
    LineBreaks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScalarSourceSegment {
    decoded_start: usize,
    decoded_end: usize,
    source: Span,
    origin: ScalarSourceSegmentOrigin,
}

impl ScalarSourceSegment {
    pub fn decoded_range(&self) -> Range<usize> {
        self.decoded_start..self.decoded_end
    }

    pub fn source(&self) -> Span {
        self.source
    }

    pub fn origin(&self) -> ScalarSourceSegmentOrigin {
        self.origin
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScalarSourceMap {
    segments: Vec<ScalarSourceSegment>,
    decoded_length: usize,
    source_start: ByteOffset,
}

impl ScalarSourceMap {
    pub(crate) fn empty_at(source_start: ByteOffset) -> Self {
        Self {
            segments: Vec::new(),
            decoded_length: 0,
            source_start,
        }
    }

    pub fn segments(&self) -> &[ScalarSourceSegment] {
        &self.segments
    }

    /// The segments that hold a part of the decoded range.
    pub fn segments_in_decoded_range(&self, decoded: Range<usize>) -> &[ScalarSourceSegment] {
        &self.segments[positions_between(
            &self.segments,
            |segment| segment.decoded_end <= decoded.start,
            |segment| segment.decoded_start >= decoded.end,
        )]
    }

    pub fn verbatim_source_span(&self) -> Option<Span> {
        match self.segments.as_slice() {
            [] => Some(Span::empty_at(self.source_start)),
            [segment]
                if segment.origin == ScalarSourceSegmentOrigin::CopiedFromSource
                    && segment.decoded_range() == (0..self.decoded_length) =>
            {
                Some(segment.source)
            }
            _ => None,
        }
    }

    pub fn source_offset_of_decoded_offset(&self, decoded_offset: usize) -> Option<ByteOffset> {
        if decoded_offset == self.decoded_length {
            return Some(self.source_end());
        }
        let index = self
            .segments
            .partition_point(|segment| segment.decoded_end <= decoded_offset);
        let segment = self.segments.get(index)?;
        Some(match segment.origin {
            ScalarSourceSegmentOrigin::CopiedFromSource => ByteOffset::from_usize_saturating(
                segment.source.start().to_usize() + decoded_offset - segment.decoded_start,
            ),
            ScalarSourceSegmentOrigin::EscapeSequence | ScalarSourceSegmentOrigin::LineBreaks => {
                segment.source.start()
            }
        })
    }

    pub fn source_span_of_decoded_range(&self, decoded: Range<usize>) -> Option<Span> {
        let start = self.source_offset_of_decoded_offset(decoded.start)?;
        if decoded.end <= decoded.start {
            return (decoded.end == decoded.start).then_some(Span::empty_at(start));
        }
        if decoded.end > self.decoded_length {
            return None;
        }
        let index = self
            .segments
            .partition_point(|segment| segment.decoded_end < decoded.end);
        self.segments.get(index).map(|segment| {
            let end = match segment.origin {
                ScalarSourceSegmentOrigin::CopiedFromSource => ByteOffset::from_usize_saturating(
                    segment.source.start().to_usize() + decoded.end - segment.decoded_start,
                ),
                ScalarSourceSegmentOrigin::EscapeSequence
                | ScalarSourceSegmentOrigin::LineBreaks => segment.source.end(),
            };
            Span::between_offsets_saturating(start.to_usize(), end.to_usize())
        })
    }

    fn source_end(&self) -> ByteOffset {
        self.segments
            .last()
            .map_or(self.source_start, |segment| segment.source.end())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DecodedScalarBuilder {
    value: String,
    segments: Vec<ScalarSourceSegment>,
    source_start: usize,
}

impl DecodedScalarBuilder {
    pub(crate) fn new(source_start: usize) -> Self {
        Self {
            value: String::new(),
            segments: Vec::new(),
            source_start,
        }
    }

    pub(crate) fn push_copied(&mut self, text: &str, source_start: usize) {
        let decoded_start = self.value.len();
        self.value.push_str(text);
        let decoded_end = self.value.len();
        let source_end = source_start + text.len();
        if let Some(last) = self.segments.last_mut()
            && last.origin == ScalarSourceSegmentOrigin::CopiedFromSource
            && last.source.end().to_usize() == source_start
        {
            last.decoded_end = decoded_end;
            last.source =
                Span::between_offsets_saturating(last.source.start().to_usize(), source_end);
            return;
        }
        self.segments.push(ScalarSourceSegment {
            decoded_start,
            decoded_end,
            source: Span::between_offsets_saturating(source_start, source_end),
            origin: ScalarSourceSegmentOrigin::CopiedFromSource,
        });
    }

    pub(crate) fn push_replaced(
        &mut self,
        decoded: &str,
        source: Range<usize>,
        origin: ScalarSourceSegmentOrigin,
    ) {
        if decoded.is_empty() {
            return;
        }
        let decoded_start = self.value.len();
        self.value.push_str(decoded);
        self.segments.push(ScalarSourceSegment {
            decoded_start,
            decoded_end: self.value.len(),
            source: Span::between_offsets_saturating(source.start, source.end),
            origin,
        });
    }

    pub(crate) fn finish(self) -> (String, ScalarSourceMap) {
        let decoded_length = self.value.len();
        (
            self.value,
            ScalarSourceMap {
                segments: self.segments,
                decoded_length,
                source_start: ByteOffset::from_usize_saturating(self.source_start),
            },
        )
    }
}
