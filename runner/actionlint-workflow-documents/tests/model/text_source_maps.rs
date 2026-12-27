use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::TextSourceMap;
use actionlint_workflow_documents::model::TextSourceOrigin;
use actionlint_workflow_documents::model::TextSourceSegment;

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

fn segment(text: (u32, u32), source: (u32, u32), origin: TextSourceOrigin) -> TextSourceSegment {
    TextSourceSegment {
        text_range: span(text.0, text.1),
        source: span(source.0, source.1),
        origin,
    }
}

fn escaped_text_map() -> TextSourceMap {
    TextSourceMap::new(
        vec![
            segment((0, 3), (10, 13), TextSourceOrigin::CopiedFromSource),
            segment((3, 4), (13, 19), TextSourceOrigin::EscapeSequence),
            segment((4, 5), (19, 22), TextSourceOrigin::LineBreaks),
            segment((5, 8), (22, 25), TextSourceOrigin::CopiedFromSource),
        ],
        ByteOffset::new(8),
        ByteOffset::new(25),
    )
}

#[test]
fn copied_text_maps_offset_by_offset() {
    let map = escaped_text_map();
    similar_asserts::assert_eq!(actual: map.source_span_of(span(1, 3)), expected: Some(span(11, 13)));
    similar_asserts::assert_eq!(actual: map.source_span_of(span(5, 7)), expected: Some(span(22, 24)));
    similar_asserts::assert_eq!(
        actual: map.source_offset_of(ByteOffset::new(6)),
        expected: Some(ByteOffset::new(23))
    );
    similar_asserts::assert_eq!(actual: map.segments().len(), expected: 4);
}

#[test]
fn escapes_and_line_breaks_map_to_their_whole_source() {
    let map = escaped_text_map();
    similar_asserts::assert_eq!(actual: map.source_span_of(span(3, 4)), expected: Some(span(13, 19)));
    similar_asserts::assert_eq!(actual: map.source_span_of(span(4, 5)), expected: Some(span(19, 22)));
    similar_asserts::assert_eq!(actual: map.source_span_of(span(2, 5)), expected: Some(span(12, 22)));
    similar_asserts::assert_eq!(
        actual: map.source_offset_of(ByteOffset::new(3)),
        expected: Some(ByteOffset::new(13))
    );
}

#[test]
fn empty_spans_and_the_end_of_text_map_to_offsets() {
    let map = escaped_text_map();
    similar_asserts::assert_eq!(actual: map.source_span_of(span(8, 8)), expected: Some(span(25, 25)));
    similar_asserts::assert_eq!(actual: map.source_span_of(span(2, 2)), expected: Some(span(12, 12)));
    similar_asserts::assert_eq!(actual: map.source_span_of(span(6, 8)), expected: Some(span(23, 25)));
}

#[test]
fn spans_past_the_text_have_no_source() {
    let map = escaped_text_map();
    similar_asserts::assert_eq!(actual: map.source_span_of(span(6, 9)), expected: None);
    similar_asserts::assert_eq!(actual: map.source_span_of(span(9, 9)), expected: None);
    similar_asserts::assert_eq!(actual: TextSourceMap::default().source_span_of(span(0, 1)), expected: None);
    similar_asserts::assert_eq!(
        actual: TextSourceMap::default().source_span_of(span(0, 0)),
        expected: Some(span(0, 0))
    );
}

#[test]
fn text_outside_every_segment_has_no_source() {
    let map = TextSourceMap::new(
        vec![
            segment((0, 2), (0, 2), TextSourceOrigin::CopiedFromSource),
            segment((4, 6), (10, 12), TextSourceOrigin::CopiedFromSource),
        ],
        ByteOffset::new(8),
        ByteOffset::new(20),
    );
    similar_asserts::assert_eq!(actual: map.source_span_of(span(0, 3)), expected: None);
    similar_asserts::assert_eq!(actual: map.source_span_of(span(3, 3)), expected: None);
    similar_asserts::assert_eq!(actual: map.source_span_of(span(4, 7)), expected: None);
    similar_asserts::assert_eq!(actual: map.source_span_of(span(4, 6)), expected: Some(span(10, 12)));
}
