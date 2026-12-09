use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextChange {
    pub replaced_bytes: Range<usize>,
    pub inserted_length: usize,
}

pub fn text_change_between(old: &str, new: &str) -> TextChange {
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(old_byte, new_byte)| old_byte == new_byte)
        .count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let longest_suffix = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(longest_suffix)
        .take_while(|(old_byte, new_byte)| old_byte == new_byte)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    TextChange {
        replaced_bytes: prefix..old.len() - suffix,
        inserted_length: new.len() - suffix - prefix,
    }
}

pub fn span_after_change(span: Range<usize>, change: &TextChange) -> Option<Range<usize>> {
    let replaced = &change.replaced_bytes;
    if span.end <= replaced.start {
        Some(span)
    } else if span.start >= replaced.end {
        let start = span.start - replaced.end + replaced.start + change.inserted_length;
        Some(start..start + span.len())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;

    fn change(replaced_bytes: Range<usize>, inserted_length: usize) -> TextChange {
        TextChange {
            replaced_bytes,
            inserted_length,
        }
    }

    #[test]
    fn the_change_between_two_texts_is_the_part_between_their_common_ends() {
        similar_asserts::assert_eq!(actual: text_change_between("abc", "abc"), expected: change(3..3, 0));
        similar_asserts::assert_eq!(
            actual: text_change_between(
                indoc! {r#"
            a
            b
        "#},
                indoc! {r#"
            z
            a
            b
        "#}
            ),
            expected: change(0..0, 2)
        );
        similar_asserts::assert_eq!(
            actual: text_change_between(
                indoc! {r#"
                a
                b
            "#},
                indoc! {r#"
                a
                b
                # c
            "#}
            ),
            expected: change(4..4, 4)
        );
        similar_asserts::assert_eq!(actual: text_change_between("axc", "ayyc"), expected: change(1..2, 2));
        similar_asserts::assert_eq!(actual: text_change_between("aaa", "aa"), expected: change(2..3, 0));
        similar_asserts::assert_eq!(actual: text_change_between("é", "è"), expected: change(0..2, 2));
        similar_asserts::assert_eq!(actual: text_change_between("xé", "xè"), expected: change(1..3, 2));
    }

    #[test]
    fn a_span_before_the_change_stays_a_span_after_it_moves_and_an_overlapping_span_is_lost() {
        let insertion = change(4..4, 3);
        similar_asserts::assert_eq!(actual: span_after_change(1..4, &insertion), expected: Some(1..4));
        similar_asserts::assert_eq!(actual: span_after_change(4..6, &insertion), expected: Some(7..9));
        let replacement = change(4..6, 1);
        similar_asserts::assert_eq!(actual: span_after_change(6..8, &replacement), expected: Some(5..7));
        similar_asserts::assert_eq!(actual: span_after_change(5..8, &replacement), expected: None);
        similar_asserts::assert_eq!(actual: span_after_change(2..5, &replacement), expected: None);
    }
}
