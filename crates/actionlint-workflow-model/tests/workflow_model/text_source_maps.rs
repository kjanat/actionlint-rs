use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{TextSourceMap, TextSourceOrigin, TextSourceSegment};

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
    assert_eq!(map.source_span_of(span(1, 3)), Some(span(11, 13)));
    assert_eq!(map.source_span_of(span(5, 7)), Some(span(22, 24)));
    assert_eq!(
        map.source_offset_of(ByteOffset::new(6)),
        Some(ByteOffset::new(23))
    );
    assert_eq!(map.segments().len(), 4);
    assert_eq!(map.text_length(), ByteOffset::new(8));
}

#[test]
fn escapes_and_line_breaks_map_to_their_whole_source() {
    let map = escaped_text_map();
    assert_eq!(map.source_span_of(span(3, 4)), Some(span(13, 19)));
    assert_eq!(map.source_span_of(span(4, 5)), Some(span(19, 22)));
    assert_eq!(map.source_span_of(span(2, 5)), Some(span(12, 22)));
    assert_eq!(
        map.source_offset_of(ByteOffset::new(3)),
        Some(ByteOffset::new(13))
    );
}

#[test]
fn empty_spans_and_the_end_of_text_map_to_offsets() {
    let map = escaped_text_map();
    assert_eq!(map.source_span_of(span(8, 8)), Some(span(25, 25)));
    assert_eq!(map.source_span_of(span(2, 2)), Some(span(12, 12)));
    assert_eq!(map.source_span_of(span(6, 8)), Some(span(23, 25)));
}

#[test]
fn spans_past_the_text_have_no_source() {
    let map = escaped_text_map();
    assert_eq!(map.source_span_of(span(6, 9)), None);
    assert_eq!(map.source_span_of(span(9, 9)), None);
    assert_eq!(TextSourceMap::default().source_span_of(span(0, 1)), None);
    assert_eq!(
        TextSourceMap::default().source_span_of(span(0, 0)),
        Some(span(0, 0))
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
    assert_eq!(map.source_span_of(span(0, 3)), None);
    assert_eq!(map.source_span_of(span(3, 3)), None);
    assert_eq!(map.source_span_of(span(4, 7)), None);
    assert_eq!(map.source_span_of(span(4, 6)), Some(span(10, 12)));
}
