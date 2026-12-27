use crate::source_text::Span;

/// Ranges that a caller numbers from zero, sorted so that the ranges around a place are found
/// without a look at the others.
///
/// A lookup reads the range that starts last before the place, then the ones that start earlier,
/// and stops where none of them reaches the place. It reads few ranges when they are the spans of
/// YAML nodes or the lines of comments, which seldom lie inside each other.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RangeLookup {
    ranges_by_start: Vec<NumberedRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct NumberedRange {
    start: u32,
    end: u32,
    number: usize,
    /// The largest end of this range and the ranges sorted before it.
    furthest_end: u32,
}

impl RangeLookup {
    pub fn of_spans(spans: impl IntoIterator<Item = Span>) -> Self {
        Self::of_first_and_last(
            spans
                .into_iter()
                .map(|span| (span.start().to_u32(), span.end().to_u32())),
        )
    }

    /// The first and the last line of each range, or another pair of numbers of which both belong
    /// to the range.
    pub fn of_first_and_last(ranges: impl IntoIterator<Item = (u32, u32)>) -> Self {
        let mut ranges_by_start: Vec<NumberedRange> = ranges
            .into_iter()
            .enumerate()
            .map(|(number, (start, end))| NumberedRange {
                start,
                end,
                number,
                furthest_end: end,
            })
            .collect();
        ranges_by_start.sort_unstable();
        let mut furthest_end = 0;
        for range in &mut ranges_by_start {
            furthest_end = range.end.max(furthest_end);
            range.furthest_end = furthest_end;
        }
        Self { ranges_by_start }
    }

    /// The lowest number of the spans that contain `span`.
    pub fn first_containing(&self, span: Span) -> Option<usize> {
        self.containing(span).min()
    }

    /// The numbers of the spans that contain `span`, the one that starts last first.
    pub fn containing(&self, span: Span) -> impl Iterator<Item = usize> {
        self.read_ranges(span.start().to_u32(), span.end().to_u32())
            .filter(move |range| range.end >= span.end().to_u32())
            .map(|range| range.number)
    }

    /// The lowest number of the spans that equal `span`.
    pub fn first_equal_to(&self, span: Span) -> Option<usize> {
        let wanted = (span.start().to_u32(), span.end().to_u32());
        let index = self
            .ranges_by_start
            .partition_point(|range| (range.start, range.end) < wanted);
        self.ranges_by_start
            .get(index)
            .filter(|range| (range.start, range.end) == wanted)
            .map(|range| range.number)
    }

    /// The numbers, in ascending order, of the spans that `span` contains.
    pub fn inside(&self, span: Span) -> Vec<usize> {
        let mut numbers: Vec<usize> = self
            .ranges_that_start_inside(span)
            .filter(|range| range.end <= span.end().to_u32())
            .map(|range| range.number)
            .collect();
        numbers.sort_unstable();
        numbers
    }

    fn ranges_that_start_inside(&self, span: Span) -> impl Iterator<Item = &NumberedRange> {
        let first = self
            .ranges_by_start
            .partition_point(|range| range.start < span.start().to_u32());
        self.ranges_by_start[first..]
            .iter()
            .take_while(move |range| range.start <= span.end().to_u32())
    }

    /// The numbers, in ascending order, of the ranges that share a number with `first..=last`.
    pub fn sharing_a_number_with(&self, first: u32, last: u32) -> Vec<usize> {
        let mut numbers: Vec<usize> = self
            .read_ranges(last, first)
            .filter(|range| range.end >= first)
            .map(|range| range.number)
            .collect();
        numbers.sort_unstable();
        numbers
    }

    /// The ranges that a lookup reads: those that start at or before `latest_start`, from the last
    /// one back to where none ends at or after `earliest_end`.
    fn read_ranges(
        &self,
        latest_start: u32,
        earliest_end: u32,
    ) -> impl Iterator<Item = &NumberedRange> {
        let after = self
            .ranges_by_start
            .partition_point(|range| range.start <= latest_start);
        self.ranges_by_start[..after]
            .iter()
            .rev()
            .take_while(move |range| range.furthest_end >= earliest_end)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::source_text::ByteOffset;

    fn span(start: u32, end: u32) -> Span {
        Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
    }

    #[test]
    fn a_lookup_gives_the_spans_that_contain_a_place() {
        let spans = [
            span(20, 30),
            span(0, 10),
            span(22, 28),
            span(22, 28),
            span(40, 41),
            span(2, 9),
        ];
        let lookup = RangeLookup::of_spans(spans);
        let places = [
            span(0, 10),
            span(3, 4),
            span(9, 11),
            span(10, 10),
            span(15, 15),
            span(23, 24),
            span(20, 41),
            span(41, 41),
            span(42, 42),
        ];
        similar_asserts::assert_eq!(
            actual: places.map(|place| lookup.first_containing(place)),
            expected: places.map(|place| spans.iter().position(|span| span.contains_span(place)))
        );
        similar_asserts::assert_eq!(
            actual: places.map(|place| lookup.containing(place).collect::<BTreeSet<_>>()),
            expected: places.map(|place| {
                (0..spans.len())
                    .filter(|number| spans[*number].contains_span(place))
                    .collect::<BTreeSet<_>>()
            })
        );
    }

    #[test]
    fn a_lookup_gives_the_first_span_that_equals_a_span() {
        let lookup = RangeLookup::of_spans([span(5, 9), span(0, 9), span(5, 9), span(5, 7)]);
        similar_asserts::assert_eq!(
            actual: [span(5, 9), span(0, 9), span(5, 7), span(5, 8), span(6, 9)]
                .map(|wanted| lookup.first_equal_to(wanted)),
            expected: [Some(0), Some(1), Some(3), None, None]
        );
    }

    #[test]
    fn a_lookup_gives_every_span_inside_a_span_in_ascending_order() {
        let spans = [
            span(8, 9),
            span(3, 5),
            span(2, 12),
            span(3, 3),
            span(10, 10),
            span(10, 11),
        ];
        let lookup = RangeLookup::of_spans(spans);
        let places = [span(3, 10), span(0, 20), span(4, 7), span(10, 10)];
        similar_asserts::assert_eq!(
            actual: places.map(|place| lookup.inside(place)),
            expected: places.map(|place| {
                (0..spans.len())
                    .filter(|number| place.contains_span(spans[*number]))
                    .collect::<Vec<_>>()
            })
        );
    }

    #[test]
    fn a_lookup_gives_every_line_range_that_shares_a_line_in_ascending_order() {
        let lookup = RangeLookup::of_first_and_last([(7, 9), (1, 3), (3, 3), (4, 8)]);
        similar_asserts::assert_eq!(
            actual: [(3, 3), (2, 7), (9, 12), (10, 12), (0, 0)]
                .map(|(first, last)| lookup.sharing_a_number_with(first, last)),
            expected: [vec![1, 2], vec![0, 1, 2, 3], vec![0], vec![], vec![]]
        );
    }

    #[test]
    fn a_lookup_reads_as_many_ranges_among_many_as_among_few() {
        let ranges_read_at_the_last_step = |step_count: u32| {
            let lookup =
                RangeLookup::of_spans((0..step_count).map(|step| span(step * 10, step * 10 + 9)));
            let last = (step_count - 1) * 10;
            (
                lookup.read_ranges(last + 1, last + 2).count(),
                lookup
                    .ranges_that_start_inside(span(last, last + 9))
                    .count(),
            )
        };
        similar_asserts::assert_eq!(
            actual: [10, 10_000].map(ranges_read_at_the_last_step),
            expected: [(1, 1), (1, 1)]
        );
    }
}
