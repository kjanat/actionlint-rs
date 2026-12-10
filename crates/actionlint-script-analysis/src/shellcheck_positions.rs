use rshellcheck_core::Position;

const TAB_STOP_WIDTH: usize = 8;

/// ShellCheck counts lines and columns from 1 and advances a tab to the next multiple of 8, as
/// rshellcheck-core src/interface.rs documents for Position.
pub(crate) fn byte_offset_of(text: &str, position: &Position) -> Option<usize> {
    let line_index = usize::try_from(position.line).ok()?.checked_sub(1)?;
    let target_column = usize::try_from(position.column).ok()?;
    let line_start = if line_index == 0 {
        0
    } else {
        text.match_indices('\n')
            .nth(line_index - 1)
            .map(|(index, _)| index + 1)?
    };
    let line = text.get(line_start..)?;
    let mut column = 1;
    for (offset, character) in line.char_indices() {
        if column >= target_column || character == '\n' {
            return Some(line_start + offset);
        }
        column = match character {
            '\t' => (column - 1) / TAB_STOP_WIDTH * TAB_STOP_WIDTH + TAB_STOP_WIDTH + 1,
            _ => column + 1,
        };
        if column > target_column {
            return Some(line_start + offset);
        }
    }
    Some(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: i64, column: i64) -> Position {
        Position {
            file: String::new(),
            line,
            column,
        }
    }

    #[test]
    fn positions_become_byte_offsets_with_tabs_and_wide_characters() {
        let text = concat!("echo é\n", "\tx\n",);
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(1, 1)), expected: Some(0));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(1, 6)), expected: Some(5));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(1, 7)), expected: Some(7));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(2, 9)), expected: Some(9));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(2, 5)), expected: Some(8));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(2, 40)), expected: Some(10));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(3, 1)), expected: Some(11));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(9, 1)), expected: None);
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(0, 1)), expected: None);
        similar_asserts::assert_eq!(actual: byte_offset_of("echo", &at(1, 9)), expected: Some(4));
    }
}
