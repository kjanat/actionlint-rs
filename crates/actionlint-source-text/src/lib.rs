use std::error::Error;
use std::fmt;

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

    pub fn contains_offset(self, offset: ByteOffset) -> bool {
        self.start <= offset && offset < self.end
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceText {
    id: SourceId,
    name: String,
    text: String,
    line_starts: Vec<ByteOffset>,
}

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

    pub fn line_count(&self) -> u32 {
        self.line_starts.len() as u32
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
        let column_offset: u32 = self.text[line_start.to_usize()..offset.to_usize()]
            .chars()
            .map(|character| unit.width_of(character))
            .sum();
        Some(LineColumn {
            one_based_line: line_index as u32 + 1,
            one_based_column: column_offset + 1,
        })
    }

    pub fn offset_at(&self, position: LineColumn, unit: ColumnUnit) -> Option<ByteOffset> {
        let line = self.line_span(position.one_based_line)?;
        let mut remaining = position.one_based_column.checked_sub(1)?;
        let mut offset = line.start.0;
        for character in self.slice(line)?.chars() {
            if remaining == 0 {
                break;
            }
            remaining = remaining.checked_sub(unit.width_of(character))?;
            offset += character.len_utf8() as u32;
        }
        (remaining == 0).then_some(ByteOffset(offset))
    }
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
        assert!(outer.contains_offset(ByteOffset::new(2)));
        assert!(!outer.contains_offset(ByteOffset::new(8)));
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
        similar_asserts::assert_eq!(actual: text.line_count(), expected: 4);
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
        similar_asserts::assert_eq!(actual: text.line_count(), expected: 2);
        similar_asserts::assert_eq!(actual: text.slice(text.line_span(2).unwrap()), expected: Some(""));
        similar_asserts::assert_eq!(actual: source("").line_count(), expected: 1);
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
