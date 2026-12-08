use std::fmt::Write;

pub(crate) fn quote_like_go_string(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        push_escaped_character(&mut quoted, character, '"');
    }
    quoted.push('"');
    quoted
}

pub(crate) fn quote_like_go_rune(character: char) -> String {
    let mut quoted = String::from("'");
    push_escaped_character(&mut quoted, character, '\'');
    quoted.push('\'');
    quoted
}

pub(crate) fn quote_list_like_go<'item>(items: impl IntoIterator<Item = &'item str>) -> String {
    items
        .into_iter()
        .map(quote_like_go_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn push_escaped_character(quoted: &mut String, character: char, delimiter: char) {
    let code_point = u32::from(character);
    match character {
        '\\' => quoted.push_str("\\\\"),
        '\n' => quoted.push_str("\\n"),
        '\r' => quoted.push_str("\\r"),
        '\t' => quoted.push_str("\\t"),
        '\x07' => quoted.push_str("\\a"),
        '\x08' => quoted.push_str("\\b"),
        '\x0b' => quoted.push_str("\\v"),
        '\x0c' => quoted.push_str("\\f"),
        _ if character == delimiter => {
            quoted.push('\\');
            quoted.push(character);
        }
        _ if character.is_control() && code_point < 0x80 => {
            let _ = write!(quoted, "\\x{code_point:02x}");
        }
        _ if !is_printable_like_go(character) => {
            if code_point <= 0xffff {
                let _ = write!(quoted, "\\u{code_point:04x}");
            } else {
                let _ = write!(quoted, "\\U{code_point:08x}");
            }
        }
        _ => quoted.push(character),
    }
}

fn is_printable_like_go(character: char) -> bool {
    !(character.is_control()
        || (character.is_whitespace() && character != ' ')
        || character.escape_debug().to_string().starts_with("\\u{"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_escape_like_go_strconv_quote() {
        for (text, quoted) in [
            ("plain", "\"plain\""),
            ("say \"hi\"", "\"say \\\"hi\\\"\""),
            ("it's", "\"it's\""),
            ("a\\b", "\"a\\\\b\""),
            ("\n\r\t\x07\x08\x0b\x0c", "\"\\n\\r\\t\\a\\b\\v\\f\""),
            ("\x01", "\"\\x01\""),
            (
                "\u{00a0}\u{200b}\u{feff}\u{0085}",
                "\"\\u00a0\\u200b\\ufeff\\u0085\"",
            ),
            ("\u{e0001}", "\"\\U000e0001\""),
            ("λé🙂", "\"λé🙂\""),
        ] {
            assert_eq!(quote_like_go_string(text), quoted, "{text:?}");
        }
    }

    #[test]
    fn runes_escape_the_single_quote_delimiter_only() {
        assert_eq!(quote_like_go_rune('\''), "'\\''");
        assert_eq!(quote_like_go_rune('"'), "'\"'");
        assert_eq!(quote_like_go_rune('λ'), "'λ'");
        assert_eq!(quote_like_go_rune('\u{00a0}'), "'\\u00a0'");
    }

    #[test]
    fn lists_join_quoted_items_with_commas() {
        assert_eq!(quote_list_like_go(["IDENT", "("]), "\"IDENT\", \"(\"");
        assert_eq!(quote_list_like_go([]), "");
    }
}
