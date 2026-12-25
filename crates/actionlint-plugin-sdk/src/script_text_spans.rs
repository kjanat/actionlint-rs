use crate::bindings::actionlint::plugin::types;

impl types::RunScript {
    pub fn document_span(&self, start: u32, end: u32) -> Option<types::Span> {
        let text_length = u32::try_from(self.text.len()).ok()?;
        if start > end || end > text_length {
            return None;
        }
        let document_start = if start == text_length {
            self.segments
                .last()
                .map_or(self.span.end, |segment| segment.document.end)
        } else {
            let segment = self
                .segments
                .iter()
                .find(|segment| segment.text.start <= start && start < segment.text.end)?;
            match segment.kind {
                types::SourceSegmentKind::Copied => {
                    segment.document.start + (start - segment.text.start)
                }
                types::SourceSegmentKind::EscapeSequence | types::SourceSegmentKind::LineBreaks => {
                    segment.document.start
                }
            }
        };
        if start == end {
            return Some(types::Span {
                start: document_start,
                end: document_start,
            });
        }
        let segment = self
            .segments
            .iter()
            .find(|segment| segment.text.start < end && end <= segment.text.end)?;
        let document_end = match segment.kind {
            types::SourceSegmentKind::Copied => segment.document.start + (end - segment.text.start),
            types::SourceSegmentKind::EscapeSequence | types::SourceSegmentKind::LineBreaks => {
                segment.document.end
            }
        };
        Some(types::Span {
            start: document_start,
            end: document_end.max(document_start),
        })
    }

    /// The document span of `start..end` of the script text, when both ends lie in one segment that
    /// the document holds verbatim.
    pub fn exact_document_span(&self, start: u32, end: u32) -> Option<types::Span> {
        if start > end {
            return None;
        }
        let segment = self.segments.iter().find(|segment| {
            segment.kind == types::SourceSegmentKind::Copied
                && segment.text.start <= start
                && end <= segment.text.end
        })?;
        Some(types::Span {
            start: segment.document.start + (start - segment.text.start),
            end: segment.document.start + (end - segment.text.start),
        })
    }
}
