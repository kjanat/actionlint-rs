mod range_lookup;
mod sorted_lookup;
mod values_by_key;

use std::error::Error;
use std::fmt;
use std::sync::OnceLock;

pub use crate::source_text::range_lookup::RangeLookup;
pub use crate::source_text::sorted_lookup::positions_between;
pub use crate::source_text::values_by_key::ValuesByKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceId(u32);

impl SourceId {
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    pub const fn index(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ByteOffset(u32);

impl ByteOffset {
    pub const ZERO: Self = Self(0);

    pub const fn new(offset: u32) -> Self {
        Self(offset)
    }

    pub fn from_usize(offset: usize) -> Option<Self> {
        u32::try_from(offset).ok().map(Self)
    }

    /// An offset above the largest byte offset, `u32::MAX`, becomes that largest offset.
    pub fn from_usize_saturating(offset: usize) -> Self {
        Self::from_usize(offset).unwrap_or(Self(u32::MAX))
    }

    pub const fn to_u32(self) -> u32 {
        self.0
    }

    pub const fn to_usize(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Span {
    start: ByteOffset,
    end: ByteOffset,
}

impl Span {
    pub fn new(start: ByteOffset, end: ByteOffset) -> Option<Self> {
        (start <= end).then_some(Self { start, end })
    }

    /// Each offset converts with [`ByteOffset::from_usize_saturating`].
    /// An `end` before `start` gives an empty span at `start`.
    pub fn between_offsets_saturating(start: usize, end: usize) -> Self {
        let start = ByteOffset::from_usize_saturating(start);
        let end = ByteOffset::from_usize_saturating(end);
        Self::new(start, end).unwrap_or(Self::empty_at(start))
    }

    pub const fn empty_at(offset: ByteOffset) -> Self {
        Self {
            start: offset,
            end: offset,
        }
    }

    pub const fn start(self) -> ByteOffset {
        self.start
    }

    pub const fn end(self) -> ByteOffset {
        self.end
    }

    pub const fn len(self) -> u32 {
        self.end.0 - self.start.0
    }

    pub const fn is_empty(self) -> bool {
        self.start.0 == self.end.0
    }

    pub fn contains_span(self, other: Self) -> bool {
        self.start <= other.start && other.end <= self.end
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }

    pub fn cover(self, other: Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColumnUnit {
    Utf8Bytes,
    Utf16CodeUnits,
    UnicodeScalarValues,
}

impl ColumnUnit {
    fn width_of(self, character: char) -> u32 {
        match self {
            Self::Utf8Bytes => character.len_utf8() as u32,
            Self::Utf16CodeUnits => character.len_utf16() as u32,
            Self::UnicodeScalarValues => 1,
        }
    }

    fn width_of_text(self, text: &str) -> u32 {
        if text.is_ascii() {
            return text.len() as u32;
        }
        text.chars().map(|character| self.width_of(character)).sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LineColumn {
    pub one_based_line: u32,
    pub one_based_column: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceTextTooLarge {
    pub length_in_bytes: usize,
}

impl fmt::Display for SourceTextTooLarge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "source text has {} bytes, the limit is {} bytes",
            self.length_in_bytes,
            u32::MAX
        )
    }
}

impl Error for SourceTextTooLarge {}

fn require_length_in_bytes_that_a_byte_offset_holds(
    length_in_bytes: usize,
) -> Result<(), SourceTextTooLarge> {
    match u32::try_from(length_in_bytes) {
        Ok(_) => Ok(()),
        Err(_) => Err(SourceTextTooLarge { length_in_bytes }),
    }
}

/// The bytes from one place of [`CountedPlaces`] to the next. A place inside a character moves to
/// the start of that character.
const BYTES_BETWEEN_COUNTED_PLACES: usize = 256;

/// A place in a text with the widths of all characters before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CountedPlace {
    offset: usize,
    utf16_code_units: u32,
    unicode_scalar_values: u32,
}

impl CountedPlace {
    const START: Self = Self {
        offset: 0,
        utf16_code_units: 0,
        unicode_scalar_values: 0,
    };

    fn width_before(&self, unit: ColumnUnit) -> u32 {
        match unit {
            ColumnUnit::Utf8Bytes => self.offset as u32,
            ColumnUnit::Utf16CodeUnits => self.utf16_code_units,
            ColumnUnit::UnicodeScalarValues => self.unicode_scalar_values,
        }
    }
}

/// Places at equal distances in a text. The column of an offset in a long line counts only the
/// characters after the nearest place.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CountedPlaces {
    places: Vec<CountedPlace>,
}

impl CountedPlaces {
    fn of(text: &str) -> Self {
        let mut place = CountedPlace::START;
        let mut places = vec![place];
        while place.offset + BYTES_BETWEEN_COUNTED_PLACES <= text.len() {
            let end = text.floor_char_boundary(places.len() * BYTES_BETWEEN_COUNTED_PLACES);
            let passed = &text[place.offset..end];
            place.utf16_code_units += ColumnUnit::Utf16CodeUnits.width_of_text(passed);
            place.unicode_scalar_values += ColumnUnit::UnicodeScalarValues.width_of_text(passed);
            place.offset = end;
            places.push(place);
        }
        Self { places }
    }

    fn last_at_or_before_offset(&self, offset: usize) -> CountedPlace {
        self.places
            .get(offset / BYTES_BETWEEN_COUNTED_PLACES)
            .or(self.places.last())
            .copied()
            .unwrap_or(CountedPlace::START)
    }

    fn last_with_width_up_to(&self, width: u32, unit: ColumnUnit) -> CountedPlace {
        let after = self
            .places
            .partition_point(|place| place.width_before(unit) <= width);
        after
            .checked_sub(1)
            .and_then(|index| self.places.get(index))
            .copied()
            .unwrap_or(CountedPlace::START)
    }
}

#[derive(Debug, Clone)]
pub struct SourceText {
    id: SourceId,
    name: String,
    text: String,
    line_starts: Vec<ByteOffset>,
    /// Counted for the first column more than [`BYTES_BETWEEN_COUNTED_PLACES`] into its line.
    counted_places: OnceLock<CountedPlaces>,
}

/// The line starts and the counted places follow from the text.
impl PartialEq for SourceText {
    fn eq(&self, other: &Self) -> bool {
        (self.id, &self.name, &self.text) == (other.id, &other.name, &other.text)
    }
}

impl Eq for SourceText {}

impl SourceText {
    pub fn new(
        id: SourceId,
        name: impl Into<String>,
        text: impl Into<String>,
    ) -> Result<Self, SourceTextTooLarge> {
        let text = text.into();
        require_length_in_bytes_that_a_byte_offset_holds(text.len())?;
        let line_starts = line_starts_of(&text);
        Ok(Self {
            id,
            name: name.into(),
            text,
            line_starts,
            counted_places: OnceLock::new(),
        })
    }

    pub fn id(&self) -> SourceId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn end_offset(&self) -> ByteOffset {
        ByteOffset(self.text.len() as u32)
    }

    pub fn full_span(&self) -> Span {
        Span {
            start: ByteOffset::ZERO,
            end: self.end_offset(),
        }
    }

    pub fn slice(&self, span: Span) -> Option<&str> {
        self.text.get(span.start.to_usize()..span.end.to_usize())
    }

    pub fn line_span(&self, one_based_line: u32) -> Option<Span> {
        let index = one_based_line.checked_sub(1)? as usize;
        let start = *self.line_starts.get(index)?;
        let end = match self.line_starts.get(index + 1) {
            Some(next_line_start) => {
                let with_terminator = &self.text[start.to_usize()..next_line_start.to_usize()];
                let terminator_length = if with_terminator.ends_with("\r\n") {
                    2
                } else {
                    1
                };
                ByteOffset(next_line_start.0 - terminator_length)
            }
            None => self.end_offset(),
        };
        Some(Span { start, end })
    }

    pub fn line_column(&self, offset: ByteOffset, unit: ColumnUnit) -> Option<LineColumn> {
        if !self.text.is_char_boundary(offset.to_usize()) || offset > self.end_offset() {
            return None;
        }
        let line_index = self
            .line_starts
            .partition_point(|line_start| *line_start <= offset)
            - 1;
        let line_start = self.line_starts[line_index];
        let column_offset = if is_short(line_start, offset) {
            unit.width_of_text(&self.text[line_start.to_usize()..offset.to_usize()])
        } else {
            self.width_before(offset, unit) - self.width_before(line_start, unit)
        };
        Some(LineColumn {
            one_based_line: line_index as u32 + 1,
            one_based_column: column_offset + 1,
        })
    }

    /// The width of the text before a character boundary.
    fn width_before(&self, offset: ByteOffset, unit: ColumnUnit) -> u32 {
        let offset = offset.to_usize();
        let place = self.counted_places().last_at_or_before_offset(offset);
        place.width_before(unit) + unit.width_of_text(&self.text[place.offset..offset])
    }

    fn counted_places(&self) -> &CountedPlaces {
        self.counted_places
            .get_or_init(|| CountedPlaces::of(&self.text))
    }

    pub fn offset_at(&self, position: LineColumn, unit: ColumnUnit) -> Option<ByteOffset> {
        let line = self.line_span(position.one_based_line)?;
        let wanted_width_in_the_line = position.one_based_column.checked_sub(1)?;
        let (start, mut remaining) = if is_short(line.start, line.end) {
            (line.start.to_usize(), wanted_width_in_the_line)
        } else {
            let wanted_width = self
                .width_before(line.start, unit)
                .checked_add(wanted_width_in_the_line)?;
            let place = self
                .counted_places()
                .last_with_width_up_to(wanted_width, unit);
            let start = line.start.max(ByteOffset(place.offset as u32));
            if start > line.end {
                return None;
            }
            (
                start.to_usize(),
                wanted_width - self.width_before(start, unit),
            )
        };
        let mut offset = start as u32;
        for character in self.text[start..line.end.to_usize()].chars() {
            if remaining == 0 {
                break;
            }
            remaining = remaining.checked_sub(unit.width_of(character))?;
            offset += character.len_utf8() as u32;
        }
        (remaining == 0).then_some(ByteOffset(offset))
    }
}

/// Whether the characters between two places are few enough to count without a counted place.
fn is_short(start: ByteOffset, end: ByteOffset) -> bool {
    end.to_usize() - start.to_usize() <= BYTES_BETWEEN_COUNTED_PLACES
}

fn line_starts_of(text: &str) -> Vec<ByteOffset> {
    let bytes = text.as_bytes();
    let mut line_starts = vec![ByteOffset::ZERO];
    let mut index = 0;
    while index < bytes.len() {
        let terminator_length = match bytes[index] {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => 2,
            b'\r' | b'\n' => 1,
            _ => 0,
        };
        if terminator_length == 0 {
            index += 1;
        } else {
            index += terminator_length;
            line_starts.push(ByteOffset(index as u32));
        }
    }
    line_starts
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;

    fn source(text: &str) -> SourceText {
        SourceText::new(SourceId::new(7), "workflow.yml", text).unwrap()
    }

    fn position(one_based_line: u32, one_based_column: u32) -> LineColumn {
        LineColumn {
            one_based_line,
            one_based_column,
        }
    }

    #[test]
    fn span_requires_start_at_or_before_end() {
        assert!(Span::new(ByteOffset::new(3), ByteOffset::new(2)).is_none());
        let span = Span::new(ByteOffset::new(2), ByteOffset::new(5)).unwrap();
        similar_asserts::assert_eq!(actual: span.len(), expected: 3);
        assert!(!span.is_empty());
        assert!(Span::empty_at(ByteOffset::new(4)).is_empty());
    }

    #[test]
    fn span_relations_use_half_open_ranges() {
        let outer = Span::new(ByteOffset::new(2), ByteOffset::new(8)).unwrap();
        let inner = Span::new(ByteOffset::new(3), ByteOffset::new(8)).unwrap();
        let after = Span::new(ByteOffset::new(8), ByteOffset::new(9)).unwrap();
        assert!(outer.contains_span(inner));
        assert!(!inner.contains_span(outer));
        assert!(outer.overlaps(inner));
        assert!(!outer.overlaps(after));
        similar_asserts::assert_eq!(
            actual: inner.cover(after),
            expected: Span::new(ByteOffset::new(3), ByteOffset::new(9)).unwrap()
        );
    }

    #[test]
    fn lines_end_at_line_feed_carriage_return_and_the_pair() {
        let text = source(concat!("a\n", "bb\r\n", "ccc\rd",));
        similar_asserts::assert_eq!(actual: text.slice(text.line_span(1).unwrap()), expected: Some("a"));
        similar_asserts::assert_eq!(actual: text.slice(text.line_span(2).unwrap()), expected: Some("bb"));
        similar_asserts::assert_eq!(actual: text.slice(text.line_span(3).unwrap()), expected: Some("ccc"));
        similar_asserts::assert_eq!(actual: text.slice(text.line_span(4).unwrap()), expected: Some("d"));
        assert!(text.line_span(0).is_none());
        assert!(text.line_span(5).is_none());
    }

    #[test]
    fn a_trailing_terminator_starts_an_empty_last_line() {
        let text = source("a\n");
        similar_asserts::assert_eq!(actual: text.slice(text.line_span(2).unwrap()), expected: Some(""));
    }

    #[test]
    fn columns_count_in_the_requested_unit() {
        let text = source(indoc! {r#"
            ab
            é😀x"#});
        let offset_of_x = ByteOffset::new(3 + 2 + 4);
        similar_asserts::assert_eq!(
            actual: text.line_column(offset_of_x, ColumnUnit::Utf8Bytes),
            expected: Some(position(2, 7))
        );
        similar_asserts::assert_eq!(
            actual: text.line_column(offset_of_x, ColumnUnit::Utf16CodeUnits),
            expected: Some(position(2, 4))
        );
        similar_asserts::assert_eq!(
            actual: text.line_column(offset_of_x, ColumnUnit::UnicodeScalarValues),
            expected: Some(position(2, 3))
        );
    }

    #[test]
    fn line_column_covers_line_starts_and_the_end_of_text() {
        let text = source(indoc! {r#"
            ab
            cd"#});
        similar_asserts::assert_eq!(
            actual: text.line_column(ByteOffset::new(0), ColumnUnit::Utf8Bytes),
            expected: Some(position(1, 1))
        );
        similar_asserts::assert_eq!(
            actual: text.line_column(ByteOffset::new(2), ColumnUnit::Utf8Bytes),
            expected: Some(position(1, 3))
        );
        similar_asserts::assert_eq!(
            actual: text.line_column(ByteOffset::new(3), ColumnUnit::Utf8Bytes),
            expected: Some(position(2, 1))
        );
        similar_asserts::assert_eq!(
            actual: text.line_column(text.end_offset(), ColumnUnit::Utf8Bytes),
            expected: Some(position(2, 3))
        );
    }

    const COLUMN_UNITS: [ColumnUnit; 3] = [
        ColumnUnit::Utf8Bytes,
        ColumnUnit::Utf16CodeUnits,
        ColumnUnit::UnicodeScalarValues,
    ];

    fn line_and_column_in_every_unit(text: &SourceText, offset: u32) -> [Option<LineColumn>; 3] {
        [
            ColumnUnit::Utf8Bytes,
            ColumnUnit::Utf16CodeUnits,
            ColumnUnit::UnicodeScalarValues,
        ]
        .map(|unit| text.line_column(ByteOffset::new(offset), unit))
    }

    #[test]
    fn line_column_starts_a_new_line_after_a_carriage_return_line_feed_pair() {
        let text = source(concat!("ab\r\n", "cd"));
        similar_asserts::assert_eq!(
            actual: [4, 5].map(|offset| text.line_column(ByteOffset::new(offset), ColumnUnit::Utf8Bytes)),
            expected: [Some(position(2, 1)), Some(position(2, 2))],
        );
    }

    #[test]
    fn line_column_starts_a_new_line_after_a_lone_carriage_return() {
        let text = source(concat!("ab\r", "cd"));
        similar_asserts::assert_eq!(
            actual: [2, 3, 4].map(|offset| text.line_column(ByteOffset::new(offset), ColumnUnit::Utf8Bytes)),
            expected: [
                Some(position(1, 3)),
                Some(position(2, 1)),
                Some(position(2, 2)),
            ],
        );
    }

    #[test]
    fn line_column_between_carriage_return_and_line_feed_stays_on_the_line_of_the_pair() {
        let text = source(concat!("ab\r\n", "cd"));
        similar_asserts::assert_eq!(
            actual: line_and_column_in_every_unit(&text, 3),
            expected: [Some(position(1, 4)); 3],
        );
    }

    #[test]
    fn line_column_at_the_end_of_a_text_with_a_trailing_terminator_is_the_empty_last_line() {
        similar_asserts::assert_eq!(
            actual: [source("a\n"), source("a\r\n"), source("a\r")]
                .map(|text| text.line_column(text.end_offset(), ColumnUnit::Utf8Bytes)),
            expected: [Some(position(2, 1)); 3],
        );
    }

    #[test]
    fn a_tab_counts_as_one_column_in_every_unit() {
        let text = source("\t\tx");
        similar_asserts::assert_eq!(
            actual: line_and_column_in_every_unit(&text, 2),
            expected: [Some(position(1, 3)); 3],
        );
    }

    #[test]
    fn a_length_of_the_largest_byte_offset_is_accepted() {
        similar_asserts::assert_eq!(
            actual: require_length_in_bytes_that_a_byte_offset_holds(4_294_967_295),
            expected: Ok(()),
        );
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_length_one_above_the_largest_byte_offset_is_rejected() {
        similar_asserts::assert_eq!(
            actual: require_length_in_bytes_that_a_byte_offset_holds(4_294_967_296),
            expected: Err(SourceTextTooLarge {
                length_in_bytes: 4_294_967_296,
            }),
        );
    }

    #[test]
    fn line_column_rejects_offsets_outside_the_text_or_inside_a_character() {
        let text = source("é");
        assert!(
            text.line_column(ByteOffset::new(1), ColumnUnit::Utf8Bytes)
                .is_none()
        );
        assert!(
            text.line_column(ByteOffset::new(3), ColumnUnit::Utf8Bytes)
                .is_none()
        );
    }

    #[test]
    fn offset_at_inverts_line_column_for_every_character_boundary() {
        let text = source(concat!("ab\r\n", "é😀x\n", "\n", "z",));
        for unit in [
            ColumnUnit::Utf8Bytes,
            ColumnUnit::Utf16CodeUnits,
            ColumnUnit::UnicodeScalarValues,
        ] {
            for (index, _) in text.text().char_indices().chain([(text.text().len(), ' ')]) {
                let offset = ByteOffset::from_usize(index).unwrap();
                let inside_terminator = index == 3;
                if inside_terminator {
                    continue;
                }
                let position = text.line_column(offset, unit).unwrap();
                similar_asserts::assert_eq!(actual: text.offset_at(position, unit), expected: Some(offset));
            }
        }
    }

    #[test]
    fn positions_in_a_long_line_agree_with_a_count_from_the_start_of_the_line() {
        let long_line = "aé😀 ".repeat(200);
        let text = source(&["ab\n", &long_line, "\r\n", &long_line].concat());
        let second_line = text.line_span(2).unwrap();
        for unit in COLUMN_UNITS {
            for (index, _) in long_line.char_indices().chain([(long_line.len(), ' ')]) {
                let offset =
                    ByteOffset::from_usize(second_line.start().to_usize() + index).unwrap();
                let counted: u32 = long_line[..index]
                    .chars()
                    .map(|character| unit.width_of(character))
                    .sum();
                let expected = position(2, counted + 1);
                similar_asserts::assert_eq!(
                    actual: (text.line_column(offset, unit), text.offset_at(expected, unit)),
                    expected: (Some(expected), Some(offset)),
                );
            }
            let width: u32 = long_line
                .chars()
                .map(|character| unit.width_of(character))
                .sum();
            similar_asserts::assert_eq!(
                actual: [width + 2, width + 3, width + 1000, u32::MAX]
                    .map(|column| text.offset_at(position(2, column), unit)),
                expected: [None; 4],
            );
        }
    }

    #[test]
    fn only_a_place_far_into_a_line_counts_the_characters_of_the_text() {
        let short_line = "a".repeat(BYTES_BETWEEN_COUNTED_PLACES);
        let long_line = [&short_line, "a"].concat();
        let text = source(&[&short_line, "\n", &long_line].concat());
        let whether_a_read_counts_the_text = |line: u32| {
            let end = text.line_span(line).unwrap().end();
            let read_a_column = text.clone();
            read_a_column.line_column(end, ColumnUnit::Utf16CodeUnits);
            let read_an_offset = text.clone();
            read_an_offset.offset_at(position(line, 1), ColumnUnit::Utf16CodeUnits);
            [read_a_column, read_an_offset].map(|text| text.counted_places.get().is_some())
        };
        similar_asserts::assert_eq!(
            actual: [1, 2].map(whether_a_read_counts_the_text),
            expected: [[false, false], [true, true]]
        );
    }

    #[test]
    fn a_text_equals_its_copy_after_a_long_line_was_read() {
        let text = source(&"a".repeat(2 * BYTES_BETWEEN_COUNTED_PLACES));
        let copy = text.clone();
        text.line_column(text.end_offset(), ColumnUnit::Utf8Bytes);
        similar_asserts::assert_eq!(actual: text, expected: copy);
    }

    #[test]
    fn a_column_counts_at_most_a_fixed_number_of_bytes_in_a_line_of_any_length() {
        for character in ["a", "é", "😀"] {
            let line = character.repeat(4 * BYTES_BETWEEN_COUNTED_PLACES);
            let places = CountedPlaces::of(&line);
            let most_bytes_counted = line
                .char_indices()
                .map(|(offset, _)| offset - places.last_at_or_before_offset(offset).offset)
                .max();
            assert!(
                most_bytes_counted < Some(BYTES_BETWEEN_COUNTED_PLACES + character.len()),
                "{character}: {most_bytes_counted:?}"
            );
        }
    }

    #[test]
    fn offset_at_rejects_columns_past_the_line_or_inside_a_character() {
        let text = source(indoc! {r#"
            a😀
            b"#});
        similar_asserts::assert_eq!(
            actual: text.offset_at(position(1, 3), ColumnUnit::UnicodeScalarValues),
            expected: Some(ByteOffset::new(5))
        );
        assert!(
            text.offset_at(position(1, 4), ColumnUnit::UnicodeScalarValues)
                .is_none()
        );
        assert!(
            text.offset_at(position(1, 3), ColumnUnit::Utf16CodeUnits)
                .is_none()
        );
        assert!(
            text.offset_at(position(1, 0), ColumnUnit::Utf8Bytes)
                .is_none()
        );
        assert!(
            text.offset_at(position(3, 1), ColumnUnit::Utf8Bytes)
                .is_none()
        );
    }

    #[test]
    fn source_text_exposes_its_identity_and_slices() {
        let text = source("name: ci");
        similar_asserts::assert_eq!(actual: text.id(), expected: SourceId::new(7));
        similar_asserts::assert_eq!(actual: text.id().index(), expected: 7);
        similar_asserts::assert_eq!(actual: text.name(), expected: "workflow.yml");
        similar_asserts::assert_eq!(actual: text.slice(text.full_span()), expected: Some("name: ci"));
        let past_the_end = Span::new(ByteOffset::new(4), ByteOffset::new(99)).unwrap();
        assert!(text.slice(past_the_end).is_none());
    }

    #[test]
    fn byte_offset_converts_from_usize_within_range() {
        similar_asserts::assert_eq!(actual: ByteOffset::from_usize(12), expected: Some(ByteOffset::new(12)));
        similar_asserts::assert_eq!(actual: ByteOffset::new(12).to_usize(), expected: 12);
        similar_asserts::assert_eq!(actual: ByteOffset::new(12).to_u32(), expected: 12);
        assert!(ByteOffset::from_usize(u32::MAX as usize + 1).is_none());
    }

    #[test]
    fn a_span_between_offsets_covers_the_range_and_is_empty_at_the_start_of_a_reversed_range() {
        similar_asserts::assert_eq!(
            actual: Span::between_offsets_saturating(2, 5),
            expected: Span::new(ByteOffset::new(2), ByteOffset::new(5)).unwrap(),
        );
        similar_asserts::assert_eq!(
            actual: Span::between_offsets_saturating(5, 2),
            expected: Span::empty_at(ByteOffset::new(5)),
        );
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn an_offset_above_the_largest_byte_offset_saturates_to_the_largest() {
        let largest = ByteOffset::new(4_294_967_295);
        similar_asserts::assert_eq!(
            actual: [4_294_967_295, 4_294_967_296].map(ByteOffset::from_usize_saturating),
            expected: [largest, largest],
        );
        similar_asserts::assert_eq!(
            actual: Span::between_offsets_saturating(2, 4_294_967_296),
            expected: Span::new(ByteOffset::new(2), largest).unwrap(),
        );
        similar_asserts::assert_eq!(
            actual: Span::between_offsets_saturating(4_294_967_296, 2),
            expected: Span::empty_at(largest),
        );
    }

    #[test]
    fn too_large_error_names_both_sizes() {
        let error = SourceTextTooLarge {
            length_in_bytes: 5_000_000_000,
        };
        similar_asserts::assert_eq!(
            actual: error.to_string(),
            expected: "source text has 5000000000 bytes, the limit is 4294967295 bytes"
        );
    }
}
