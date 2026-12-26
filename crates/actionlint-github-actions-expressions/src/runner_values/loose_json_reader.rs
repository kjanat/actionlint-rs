use std::collections::BTreeMap;
use std::collections::HashMap;

use crate::runner_values::big_integer_truncation::truncate_integer_beyond_signed_64_bit_range;
use crate::runner_values::identifier_characters::is_dotnet_letter_or_digit;
use crate::runner_values::loose_json_failure::LooseJsonReadFailure;
use crate::runner_values::loose_json_failure::LooseJsonReading;
use crate::runner_values::loose_json_failure::LooseJsonSyntaxError;
use crate::runner_values::loose_json_failure::LooseJsonSyntaxErrorReason;
use crate::runner_values::loose_json_failure::MemberCollision;
use crate::runner_values::ordinal_ignore_case::ordinal_ignore_case_key;
use crate::runner_values::runner_expression_value::RunnerExpressionValue;

const MAXIMUM_NESTING_DEPTH: usize = 64;
const MAXIMUM_INTEGER_TEXT_LENGTH: usize = 380;
const HIGH_SURROGATE_RANGE: std::ops::RangeInclusive<u32> = 0xD800..=0xDBFF;
const LOW_SURROGATE_RANGE: std::ops::RangeInclusive<u32> = 0xDC00..=0xDFFF;

type ReadResult<T> = Result<T, LooseJsonSyntaxError>;

struct Reader<'source> {
    source: &'source str,
    position: usize,
    member_collisions: Vec<MemberCollision>,
    open_constructor_count: usize,
    constructor_seen: bool,
    integer_negative_zero_seen: bool,
}

pub fn read_loose_json(source: &str) -> Result<LooseJsonReading, LooseJsonReadFailure> {
    let mut reader = Reader {
        source,
        position: 0,
        member_collisions: Vec::new(),
        open_constructor_count: 0,
        constructor_seen: false,
        integer_negative_zero_seen: false,
    };
    let value = reader
        .read_value(0, true)
        .map_err(LooseJsonReadFailure::Syntax)?;
    if reader.constructor_seen {
        return Err(LooseJsonReadFailure::UnsupportedConstructor {
            member_collisions: reader.member_collisions,
            integer_negative_zero_seen: reader.integer_negative_zero_seen,
        });
    }
    Ok(LooseJsonReading {
        value,
        member_collisions: reader.member_collisions,
        integer_negative_zero_seen: reader.integer_negative_zero_seen,
    })
}

impl Reader<'_> {
    fn fail<T>(&self, reason: LooseJsonSyntaxErrorReason) -> ReadResult<T> {
        Err(LooseJsonSyntaxError {
            byte_offset: (self.position + 1).min(self.source.len()),
            reason,
        })
    }

    fn current_byte(&self) -> u8 {
        self.source
            .as_bytes()
            .get(self.position)
            .copied()
            .unwrap_or(0)
    }

    fn current_scalar(&self) -> Option<char> {
        self.source.get(self.position..)?.chars().next()
    }

    fn remaining(&self) -> &str {
        self.source.get(self.position..).unwrap_or_default()
    }

    fn skip_whitespace(&mut self) {
        while let Some(scalar) = self.current_scalar() {
            if scalar != '\0' && !scalar.is_whitespace() {
                return;
            }
            self.position += scalar.len_utf8();
        }
    }

    fn read_comment(&mut self) -> ReadResult<String> {
        self.position += 1;
        let kind = self.current_byte();
        if kind != b'/' && kind != b'*' {
            return self.fail(LooseJsonSyntaxErrorReason::InvalidComment);
        }
        self.position += 1;
        let source = self.source;
        let rest = &source[self.position..];
        if kind == b'/' && rest.is_empty() {
            return self.fail(LooseJsonSyntaxErrorReason::UnterminatedComment);
        }
        if kind == b'/' {
            let length = rest.find(['\r', '\n']).unwrap_or(rest.len());
            self.position += length;
            return Ok(rest[..length].to_owned());
        }
        let Some(length) = rest.find("*/") else {
            return self.fail(LooseJsonSyntaxErrorReason::UnterminatedComment);
        };
        self.position += length + 2;
        Ok(rest[..length].to_owned())
    }

    fn skip_whitespace_and_comments(&mut self) -> ReadResult<()> {
        loop {
            self.skip_whitespace();
            if self.current_byte() != b'/' {
                return Ok(());
            }
            self.read_comment()?;
        }
    }

    fn read_value(&mut self, depth: usize, root: bool) -> ReadResult<RunnerExpressionValue> {
        if root {
            self.skip_whitespace();
            if self.current_byte() == b'/' {
                return self.read_comment().map(RunnerExpressionValue::String);
            }
        } else {
            self.skip_whitespace_and_comments()?;
        }
        match self.current_byte() {
            opening @ (b'{' | b'[') => {
                if depth >= MAXIMUM_NESTING_DEPTH {
                    return self.fail(LooseJsonSyntaxErrorReason::NestingTooDeep);
                }
                if opening == b'{' {
                    self.read_object(depth + 1)
                } else {
                    self.read_array(depth + 1, b']')
                }
            }
            b'\'' | b'"' => self.read_quoted().map(RunnerExpressionValue::String),
            b',' => Ok(RunnerExpressionValue::String(String::new())),
            b't' => self.read_literal("true", RunnerExpressionValue::Boolean(true)),
            b'f' => self.read_literal("false", RunnerExpressionValue::Boolean(false)),
            b'n' if self.remaining().starts_with("new") => self.read_constructor(depth),
            b'n' => self.read_literal("null", RunnerExpressionValue::Null),
            b'u' => self.read_literal("undefined", RunnerExpressionValue::String(String::new())),
            b'N' => self.read_literal("NaN", RunnerExpressionValue::Number(f64::NAN)),
            b'I' => self.read_literal("Infinity", RunnerExpressionValue::Number(f64::INFINITY)),
            b'-' if self.remaining().starts_with("-Infinity") => self.read_literal(
                "-Infinity",
                RunnerExpressionValue::Number(f64::NEG_INFINITY),
            ),
            b'-' | b'.' | b'0'..=b'9' => self.read_number(),
            _ => self.fail(LooseJsonSyntaxErrorReason::ExpectedValue),
        }
    }

    fn read_literal(
        &mut self,
        word: &str,
        value: RunnerExpressionValue,
    ) -> ReadResult<RunnerExpressionValue> {
        if !self.remaining().starts_with(word) {
            return self.fail(LooseJsonSyntaxErrorReason::InvalidLiteral);
        }
        self.position += word.len();
        if let Some(following) = self.current_scalar() {
            let starts_comment =
                self.remaining().starts_with("/*") || self.remaining().starts_with("//");
            let closes_constructor = following == ')' && self.open_constructor_count > 0;
            let ends_literal = following == '\0'
                || following.is_whitespace()
                || "}],".contains(following)
                || starts_comment
                || closes_constructor;
            if !ends_literal {
                return self.fail(LooseJsonSyntaxErrorReason::InvalidCharacterAfterLiteral {
                    found: following,
                });
            }
        }
        Ok(value)
    }

    fn read_number(&mut self) -> ReadResult<RunnerExpressionValue> {
        let source = self.source;
        let start = self.position;
        while let Some(scalar) = self.current_scalar() {
            if scalar.is_whitespace() || scalar == '\0' || ",}]) /".contains(scalar) {
                break;
            }
            if !"0123456789abcdefABCDEFxX.+-".contains(scalar) {
                return self
                    .fail(LooseJsonSyntaxErrorReason::InvalidNumberCharacter { found: scalar });
            }
            self.position += scalar.len_utf8();
        }
        let text = &source[start..self.position];
        let bytes = text.as_bytes();
        if bytes.len() > 1 && bytes[0] == b'0' && !b".eE".contains(&bytes[1]) {
            return self.read_non_decimal_integer(text);
        }
        if text.contains([
            'x', 'X', 'a', 'b', 'c', 'd', 'f', 'A', 'B', 'C', 'D', 'F', '_',
        ]) {
            return self.fail(LooseJsonSyntaxErrorReason::InvalidNumber);
        }
        let Ok(number) = text.parse::<f64>() else {
            return self.fail(LooseJsonSyntaxErrorReason::InvalidNumber);
        };
        if text.contains(['.', 'e', 'E']) {
            return Ok(RunnerExpressionValue::Number(number));
        }
        if text.len() > MAXIMUM_INTEGER_TEXT_LENGTH {
            return self.fail(LooseJsonSyntaxErrorReason::IntegerTooLong);
        }
        if number == 0.0 {
            self.integer_negative_zero_seen |= number.is_sign_negative();
            return Ok(RunnerExpressionValue::Number(0.0));
        }
        if text.parse::<i64>().is_ok() {
            return Ok(RunnerExpressionValue::Number(number));
        }
        let (negative, digits) = match text.strip_prefix('-') {
            Some(digits) => (true, digits),
            None => (false, text),
        };
        Ok(RunnerExpressionValue::Number(
            truncate_integer_beyond_signed_64_bit_range(negative, digits),
        ))
    }

    fn read_non_decimal_integer(&self, text: &str) -> ReadResult<RunnerExpressionValue> {
        let (radix, digits) = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            Some(digits) => (16, digits),
            None => (8, text),
        };
        let magnitude = if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
            None
        } else {
            u64::from_str_radix(digits, radix).ok()
        };
        let Some(magnitude) = magnitude else {
            return self.fail(LooseJsonSyntaxErrorReason::InvalidNonDecimalInteger);
        };
        Ok(RunnerExpressionValue::Number(
            signed_64_bit_reinterpretation(magnitude),
        ))
    }

    fn read_quoted(&mut self) -> ReadResult<String> {
        let quote = self.current_byte();
        self.position += 1;
        let mut text = String::new();
        while let Some(scalar) = self.current_scalar() {
            self.position += scalar.len_utf8();
            if scalar == char::from(quote) {
                return Ok(text);
            }
            if scalar != '\\' {
                text.push(scalar);
                continue;
            }
            let escape = self.current_byte();
            if self.position == self.source.len() {
                break;
            }
            self.position += 1;
            match escape {
                b'"' | b'\'' | b'/' | b'\\' => text.push(char::from(escape)),
                b'b' => text.push('\u{8}'),
                b'f' => text.push('\u{c}'),
                b'n' => text.push('\n'),
                b'r' => text.push('\r'),
                b't' => text.push('\t'),
                b'u' => self.read_unicode_escape(&mut text)?,
                _ => return self.fail(LooseJsonSyntaxErrorReason::InvalidStringEscape),
            }
        }
        self.fail(LooseJsonSyntaxErrorReason::UnterminatedString)
    }

    fn read_unicode_escape(&mut self, text: &mut String) -> ReadResult<()> {
        let mut code = self.read_code_unit()?;
        while HIGH_SURROGATE_RANGE.contains(&code) && self.remaining().starts_with("\\u") {
            self.position += 2;
            let following = self.read_code_unit()?;
            if LOW_SURROGATE_RANGE.contains(&following) {
                code = 0x10000 + ((code - 0xD800) << 10) + (following - 0xDC00);
                break;
            }
            text.push(char::REPLACEMENT_CHARACTER);
            code = following;
        }
        text.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
        Ok(())
    }

    fn read_code_unit(&mut self) -> ReadResult<u32> {
        if self.source.len() - self.position < 4 {
            return self.fail(LooseJsonSyntaxErrorReason::IncompleteUnicodeEscape);
        }
        let digits = self.source.get(self.position..self.position + 4);
        let Some(code) = digits
            .filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        else {
            return self.fail(LooseJsonSyntaxErrorReason::InvalidUnicodeEscape);
        };
        self.position += 4;
        Ok(code)
    }

    fn read_member_name(&mut self) -> ReadResult<String> {
        if matches!(self.current_byte(), b'\'' | b'"') {
            return self.read_quoted();
        }
        let start = self.position;
        while let Some(scalar) = self.current_scalar() {
            if !is_dotnet_letter_or_digit(scalar) && scalar != '_' && scalar != '$' {
                break;
            }
            self.position += scalar.len_utf8();
        }
        if start == self.position {
            return self.fail(LooseJsonSyntaxErrorReason::ExpectedMemberName);
        }
        Ok(self.source[start..self.position].to_owned())
    }

    fn read_object(&mut self, depth: usize) -> ReadResult<RunnerExpressionValue> {
        self.position += 1;
        let mut members = BTreeMap::new();
        let mut first_spelling_by_key: HashMap<String, String> = HashMap::new();
        loop {
            self.skip_whitespace_and_comments()?;
            if self.current_byte() == b'}' {
                self.position += 1;
                return Ok(RunnerExpressionValue::Object(members));
            }
            let name = self.read_member_name()?;
            let folded = ordinal_ignore_case_key(&name);
            match first_spelling_by_key.get(&folded) {
                Some(first_spelling) => self.member_collisions.push(MemberCollision {
                    first_spelling: first_spelling.clone(),
                    second_spelling: name.clone(),
                    byte_offset_after_second_spelling: self.position,
                }),
                None => {
                    first_spelling_by_key.insert(folded, name.clone());
                }
            }
            self.skip_whitespace();
            if self.current_byte() != b':' {
                return self.fail(LooseJsonSyntaxErrorReason::ExpectedColonAfterMemberName);
            }
            self.position += 1;
            let value = self.read_value(depth, false)?;
            members.insert(name, value);
            self.skip_whitespace_and_comments()?;
            if self.current_byte() == b'}' {
                self.position += 1;
                return Ok(RunnerExpressionValue::Object(members));
            }
            if self.current_byte() != b',' {
                return self.fail(LooseJsonSyntaxErrorReason::ExpectedCommaOrObjectEnd);
            }
            self.position += 1;
        }
    }

    fn read_array(&mut self, depth: usize, closing: u8) -> ReadResult<RunnerExpressionValue> {
        self.position += 1;
        let mut items = Vec::new();
        loop {
            self.skip_whitespace_and_comments()?;
            if self.current_byte() == closing {
                self.position += 1;
                return Ok(RunnerExpressionValue::Array(items));
            }
            items.push(self.read_value(depth, false)?);
            self.skip_whitespace_and_comments()?;
            if self.current_byte() == closing {
                self.position += 1;
                return Ok(RunnerExpressionValue::Array(items));
            }
            if self.current_byte() != b',' {
                return self.fail(LooseJsonSyntaxErrorReason::ExpectedCommaOrArrayEnd);
            }
            self.position += 1;
        }
    }

    fn read_constructor(&mut self, depth: usize) -> ReadResult<RunnerExpressionValue> {
        if depth >= MAXIMUM_NESTING_DEPTH {
            return self.fail(LooseJsonSyntaxErrorReason::NestingTooDeep);
        }
        self.read_literal("new", RunnerExpressionValue::Null)?;
        self.skip_whitespace();
        while let Some(scalar) = self.current_scalar() {
            if !is_dotnet_letter_or_digit(scalar) {
                break;
            }
            self.position += scalar.len_utf8();
        }
        self.skip_whitespace();
        if self.current_byte() != b'(' {
            return self.fail(LooseJsonSyntaxErrorReason::ExpectedConstructorOpeningParenthesis);
        }
        self.open_constructor_count += 1;
        let arguments = self.read_array(depth + 1, b')');
        self.open_constructor_count -= 1;
        self.constructor_seen = true;
        arguments.map(|_| RunnerExpressionValue::Null)
    }
}

fn signed_64_bit_reinterpretation(magnitude: u64) -> f64 {
    i64::from_ne_bytes(magnitude.to_ne_bytes())
        .to_string()
        .parse::<f64>()
        .unwrap_or(f64::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner_values::big_integer_truncation::MAXIMUM_FINITE_DOUBLE_DECIMAL_DIGITS;
    use crate::runner_values::big_integer_truncation::ONE_ABOVE_MAXIMUM_FINITE_DOUBLE_DECIMAL_DIGITS;
    use crate::runner_values::big_integer_truncation::TWO_TO_THE_POWER_OF_1024_DECIMAL_DIGITS;
    use LooseJsonSyntaxErrorReason as Reason;
    use indoc::indoc;

    const FROM_JSON_VALUE_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/reader_test.go#L23";
    const INVALID_SYNTAX_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/reader_test.go#L108";
    const ERROR_OFFSET_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/reader_test.go#L134";
    const UNSUPPORTED_CONSTRUCTOR_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/reader_test.go#L152";
    const NEGATIVE_ZERO_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/reader_test.go#L88";
    const COLLISION_OFFSET_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/reader_test.go#L173";
    const MEMBER_COLLISION_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/expressions/typecheck/json_member_collisions_test.go#L16";
    const COLLISIONS_DO_NOT_MASK_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/expressions/typecheck/json_member_collisions_test.go#L57";
    const INTEGER_BOUNDARY_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/integer_reference_test.go#L22";
    const LARGE_INTEGER_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/integer_reference_test.go#L72";
    const ACTION_METADATA_COLLISION_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/actioncheck/action_metadata_known_expression_test.go#L134";

    fn loose_json_member_collisions(source: &str) -> Vec<MemberCollision> {
        match read_loose_json(source) {
            Ok(reading) => reading.member_collisions,
            Err(LooseJsonReadFailure::UnsupportedConstructor {
                member_collisions, ..
            }) => member_collisions,
            Err(LooseJsonReadFailure::Syntax(_)) => Vec::new(),
        }
    }

    fn text(value: &str) -> RunnerExpressionValue {
        RunnerExpressionValue::String(value.to_owned())
    }

    fn number(value: f64) -> RunnerExpressionValue {
        RunnerExpressionValue::Number(value)
    }

    fn array(items: Vec<RunnerExpressionValue>) -> RunnerExpressionValue {
        RunnerExpressionValue::Array(items)
    }

    fn object(members: Vec<(&str, RunnerExpressionValue)>) -> RunnerExpressionValue {
        RunnerExpressionValue::Object(
            members
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        )
    }

    fn power_of_two(exponent: i32) -> f64 {
        2.0_f64.powi(exponent)
    }

    fn read_value_only(source: &str) -> RunnerExpressionValue {
        match read_loose_json(source) {
            Ok(reading) => reading.value,
            Err(failure) => panic!("{source:?}: {failure:?}"),
        }
    }

    fn syntax_error(source: &str) -> LooseJsonSyntaxError {
        match read_loose_json(source) {
            Err(LooseJsonReadFailure::Syntax(error)) => error,
            other => panic!("{source:?}: expected a syntax error, got {other:?}"),
        }
    }

    #[test]
    fn from_json_value_table() {
        for (source, expected) in [
            (
                "[/* npm ships inside nodejs */ {pm:'bun', tools:'bun'},] that is all, folks",
                array(vec![object(vec![
                    ("pm", text("bun")),
                    ("tools", text("bun")),
                ])]),
            ),
            (
                "{install_args:'nodejs uv python bun' /* npm ships inside nodejs */,} that is all, folks",
                object(vec![("install_args", text("nodejs uv python bun"))]),
            ),
            (
                "['nodejs','uv','python','bun',] // bun, if you insist",
                array(vec![
                    text("nodejs"),
                    text("uv"),
                    text("python"),
                    text("bun"),
                ]),
            ),
            (r#"/* comment */{"n":1}"#, text(" comment ")),
            (
                indoc! {r#"
                // comment
                31"#},
                text(" comment"),
            ),
            (
                r#"{"approved":/*x*/true/*y*/,"n":1}"#,
                object(vec![
                    ("approved", RunnerExpressionValue::Boolean(true)),
                    ("n", number(1.0)),
                ]),
            ),
            ("31 trailing", number(31.0)),
            ("'-0'", text("-0")),
            (r#"{"n":1}{"n":2}"#, object(vec![("n", number(1.0))])),
            ("017", number(15.0)),
            ("0x1F", number(31.0)),
            (".5", number(0.5)),
            ("1.", number(1.0)),
            ("Infinity", number(f64::INFINITY)),
            ("-Infinity", number(f64::NEG_INFINITY)),
            ("1e309", number(f64::INFINITY)),
            ("undefined", text("")),
            (",", text("")),
            ("{a:,}", object(vec![("a", text(""))])),
            ("0xffffffffffffffff", number(-1.0)),
            ("0x7fffffffffffffff", number(power_of_two(63))),
            ("0x8000000000000000", number(-power_of_two(63))),
            ("0x8000000000000001", number(-power_of_two(63))),
            ("0xffdffffffffffffe", number(-9_007_199_254_740_994.0)),
            ("01000000000000000000000", number(-power_of_two(63))),
            (
                "[undefined,,null]",
                array(vec![text(""), text(""), RunnerExpressionValue::Null]),
            ),
            (r"'😀'", text("\u{1F600}")),
            (r"'\uD800𐀀'", text("\u{FFFD}\u{10000}")),
            (r"'\uDC00'", text("\u{FFFD}")),
            (
                r#"'\"\'\\\/\b\f\n\r\t'"#,
                text(concat!("\"'\\/\u{8}\u{c}\n", "\r\t",)),
            ),
            (
                indoc! {r#"
                'line
                break'"#},
                text(indoc! {r#"
                line
                break"#}),
            ),
            (
                "{123:1,\u{e9}:2,$n:3,_n:4}",
                object(vec![
                    ("123", number(1.0)),
                    ("\u{e9}", number(2.0)),
                    ("$n", number(3.0)),
                    ("_n", number(4.0)),
                ]),
            ),
        ] {
            similar_asserts::assert_eq!(
                actual: read_value_only(source),
                expected: expected,
                "{FROM_JSON_VALUE_TABLE} {source:?}"
            );
        }
        match read_value_only("NaN") {
            RunnerExpressionValue::Number(value) => {
                assert!(value.is_nan(), "{FROM_JSON_VALUE_TABLE}")
            }
            other @ (RunnerExpressionValue::Null
            | RunnerExpressionValue::Boolean(_)
            | RunnerExpressionValue::String(_)
            | RunnerExpressionValue::Array(_)
            | RunnerExpressionValue::Object(_)) => panic!("{other:?}"),
        }
    }

    #[test]
    fn from_json_integer_negative_zero_table() {
        for source in ["-0", "[-0]", "{value:-0}", "-00"] {
            let reading = read_loose_json(source)
                .unwrap_or_else(|failure| panic!("{NEGATIVE_ZERO_TABLE} {source}: {failure:?}"));
            assert!(reading.integer_negative_zero_seen, "{source}");
        }
        similar_asserts::assert_eq!(actual: read_value_only("-0"), expected: number(0.0));
        match read_value_only("-0") {
            RunnerExpressionValue::Number(value) => assert!(value.is_sign_positive()),
            other @ (RunnerExpressionValue::Null
            | RunnerExpressionValue::Boolean(_)
            | RunnerExpressionValue::String(_)
            | RunnerExpressionValue::Array(_)
            | RunnerExpressionValue::Object(_)) => panic!("{other:?}"),
        }
        for source in ["0", "[0]", "-0.0", "-0e0", "[1,-2]"] {
            let reading = read_loose_json(source).unwrap_or_else(|failure| panic!("{failure:?}"));
            assert!(!reading.integer_negative_zero_seen, "{source}");
        }
        match read_value_only("-0.0") {
            RunnerExpressionValue::Number(value) => assert!(value.is_sign_negative()),
            other @ (RunnerExpressionValue::Null
            | RunnerExpressionValue::Boolean(_)
            | RunnerExpressionValue::String(_)
            | RunnerExpressionValue::Array(_)
            | RunnerExpressionValue::Object(_)) => panic!("{other:?}"),
        }
    }

    #[test]
    fn from_json_invalid_syntax_table() {
        let too_deep = format!("{}0{}", "[".repeat(65), "]".repeat(65));
        let too_deep_constructor = format!("{}new A()", "[".repeat(64));
        let too_long_integer = "9".repeat(381);
        for (source, reason) in [
            ("", Reason::ExpectedValue),
            (" ", Reason::ExpectedValue),
            ("0o17", Reason::InvalidNumberCharacter { found: 'o' }),
            ("+1", Reason::ExpectedValue),
            ("08", Reason::InvalidNonDecimalInteger),
            ("0x", Reason::InvalidNonDecimalInteger),
            ("0x10000000000000000", Reason::InvalidNonDecimalInteger),
            ("0x+1", Reason::InvalidNonDecimalInteger),
            ("truex", Reason::InvalidCharacterAfterLiteral { found: 'x' }),
            ("31trailing", Reason::InvalidNumberCharacter { found: 't' }),
            ("[1 2]", Reason::ExpectedCommaOrArrayEnd),
            ("{a:1 b:2}", Reason::ExpectedCommaOrObjectEnd),
            ("{a:}", Reason::ExpectedValue),
            ("[", Reason::ExpectedValue),
            ("{", Reason::ExpectedMemberName),
            ("'unterminated", Reason::UnterminatedString),
            ("'unterminated\\", Reason::UnterminatedString),
            (r#""\x20""#, Reason::InvalidStringEscape),
            (r#""\uZZZZ""#, Reason::InvalidUnicodeEscape),
            (r#""\u+123""#, Reason::InvalidUnicodeEscape),
            (r"'\u12", Reason::IncompleteUnicodeEscape),
            (r"'\uD800\u12", Reason::IncompleteUnicodeEscape),
            ("/* unterminated", Reason::UnterminatedComment),
            ("[/* unterminated", Reason::UnterminatedComment),
            ("/x", Reason::InvalidComment),
            ("/", Reason::InvalidComment),
            ("{a/*comment*/:1}", Reason::ExpectedColonAfterMemberName),
            ("{a-b:1}", Reason::ExpectedColonAfterMemberName),
            ("[1e]", Reason::InvalidNumber),
            ("1a", Reason::InvalidNumber),
            ("-", Reason::InvalidNumber),
            ("new Date(", Reason::ExpectedValue),
            ("new Date(0 1)", Reason::ExpectedCommaOrArrayEnd),
            ("[new Date(0) false]", Reason::ExpectedCommaOrArrayEnd),
            (
                "new Foo_bar()",
                Reason::ExpectedConstructorOpeningParenthesis,
            ),
            (
                "newDate()",
                Reason::InvalidCharacterAfterLiteral { found: 'D' },
            ),
            ("tru", Reason::InvalidLiteral),
            ("{\u{10400}:1}", Reason::ExpectedMemberName),
            ("{a\u{2160}:1}", Reason::ExpectedColonAfterMemberName),
            (
                "new \u{10400}()",
                Reason::ExpectedConstructorOpeningParenthesis,
            ),
            (too_deep.as_str(), Reason::NestingTooDeep),
            (too_deep_constructor.as_str(), Reason::NestingTooDeep),
            (too_long_integer.as_str(), Reason::IntegerTooLong),
        ] {
            similar_asserts::assert_eq!(
                actual: syntax_error(source).reason,
                expected: reason,
                "{INVALID_SYNTAX_TABLE} {source:?}"
            );
        }
    }

    #[test]
    fn nesting_of_sixty_four_containers_is_accepted() {
        let source = format!("{}0{}", "[".repeat(64), "]".repeat(64));
        similar_asserts::assert_eq!(
            actual: read_loose_json(&source).err(),
            expected: None,
        );
    }

    #[test]
    fn from_json_error_offset_table() {
        for (source, offset) in [
            (r#"{"foo": true"#, 12),
            ("", 0),
            ("[1 x]", 4),
            ("\u{e9}", 1),
        ] {
            similar_asserts::assert_eq!(
                actual: syntax_error(source).byte_offset,
                expected: offset,
                "{ERROR_OFFSET_TABLE} {source:?}"
            );
        }
    }

    #[test]
    fn from_json_unsupported_constructor_table() {
        for source in [
            "new Date(0)",
            "{a:new Date(0),}",
            "[new Foo(true,undefined,)]",
        ] {
            match read_loose_json(source) {
                Err(LooseJsonReadFailure::UnsupportedConstructor { .. }) => {}
                other => panic!("{UNSUPPORTED_CONSTRUCTOR_TABLE} {source}: {other:?}"),
            }
        }
        match read_loose_json("{a:new Date(0), A:1}") {
            Err(LooseJsonReadFailure::UnsupportedConstructor {
                member_collisions, ..
            }) => similar_asserts::assert_eq!(actual: member_collisions.len(), expected: 1),
            other => panic!("{other:?}"),
        }
        match read_loose_json("[-0, new Date(0)]") {
            Err(LooseJsonReadFailure::UnsupportedConstructor {
                integer_negative_zero_seen,
                ..
            }) => assert!(integer_negative_zero_seen),
            other => panic!("{other:?}"),
        }
        similar_asserts::assert_eq!(
            actual: loose_json_member_collisions("{a:new Date(0), A:1}").len(),
            expected: 1
        );
    }

    #[test]
    fn from_json_collision_offset_table() {
        let source = "{/*\u{3c0}*/ '\u{e9}':1, \u{c9}:2, '\\u00e9':3,} trailing";
        let after_capital = source.find("\u{c9}:").map(|index| index + "\u{c9}".len());
        let after_escaped = source
            .find("'\\u00e9'")
            .map(|index| index + "'\\u00e9'".len());
        similar_asserts::assert_eq!(
            actual: loose_json_member_collisions(source),
            expected: vec![
                MemberCollision {
                    first_spelling: "\u{e9}".to_owned(),
                    second_spelling: "\u{c9}".to_owned(),
                    byte_offset_after_second_spelling: after_capital.unwrap_or_default(),
                },
                MemberCollision {
                    first_spelling: "\u{e9}".to_owned(),
                    second_spelling: "\u{e9}".to_owned(),
                    byte_offset_after_second_spelling: after_escaped.unwrap_or_default(),
                },
            ],
            "{COLLISION_OFFSET_TABLE}"
        );
        similar_asserts::assert_eq!(
            actual: loose_json_member_collisions(r#"/*comment*/{"a":1,"A":2}"#),
            expected: [],
        );
    }

    #[test]
    fn json_member_collision_count_table() {
        for (source, count) in [
            (r#"{"approved":false,"APPROVED":true}"#, 1),
            (r#"{"approved":false,"approved":true}"#, 1),
            (r#"[{"a":1,"A":2},{"nested":{"b":1,"B":2}}]"#, 2),
            (r#"{"a":1,"A":2}"#, 1),
            ("{\"\u{c9}\":1,\"\u{e9}\":2}", 1),
            ("{\"\u{df}\":1,\"SS\":2}", 0),
            ("{\"\u{131}\":1,\"I\":2,\"\u{17f}\":3,\"S\":4}", 0),
            (r#"[{"a":1},{"A":2}]"#, 0),
            (r#"{"a":{"A":2}}"#, 0),
            (r#"{"approved":false,"denied":true}"#, 0),
            (r#"{"a":1,"A":2} trailing"#, 1),
            (r#"{"a":1,"A":2} {}"#, 1),
            (r#"{"a":1,"A":2} null"#, 1),
            (r#"[{"a":1,"A":2}] false"#, 1),
            (concat!("{\"a\":1,\"A\":2} \n", "\t",), 1),
            (r#"{"a":1,"A":2,"a":3}"#, 2),
        ] {
            similar_asserts::assert_eq!(
                actual: loose_json_member_collisions(source).len(),
                expected: count,
                "{MEMBER_COLLISION_TABLE} {source:?}"
            );
        }
        similar_asserts::assert_eq!(
            actual: loose_json_member_collisions(r#"{"VALUE":"a","value":"b"}"#).len(),
            expected: 1,
            "{ACTION_METADATA_COLLISION_TABLE}"
        );
    }

    #[test]
    fn collisions_do_not_mask_invalid_json_table() {
        for source in [
            r#"{"a":1,"A":2"#,
            r#"[{"a":1,"A":2} false]"#,
            r#"{"a":1,"A":2,,}"#,
            r#"{"a":1,"A":2 /* unterminated"#,
        ] {
            similar_asserts::assert_eq!(
                actual: loose_json_member_collisions(source),
                expected: [],
                "{COLLISIONS_DO_NOT_MASK_TABLE} {source:?}"
            );
        }
    }

    #[test]
    fn duplicate_exact_names_keep_the_last_value() {
        similar_asserts::assert_eq!(
            actual: read_value_only(r#"{"role":"user","role":"admin"}"#),
            expected: object(vec![("role", text("admin"))]),
        );
    }

    #[test]
    fn integer_boundary_table() {
        enum Expectation {
            Value(f64),
            Invalid,
        }
        use Expectation::Invalid;
        use Expectation::Value;
        for (name, source, expectation) in [
            (
                "hex signed maximum",
                "0x7fffffffffffffff",
                Value(power_of_two(63)),
            ),
            (
                "hex sign bit",
                "0x8000000000000000",
                Value(-power_of_two(63)),
            ),
            ("hex all bits", "0xffffffffffffffff", Value(-1.0)),
            ("hex overflow", "0x10000000000000000", Invalid),
            (
                "octal signed maximum",
                "0777777777777777777777",
                Value(power_of_two(63)),
            ),
            (
                "octal sign bit",
                "01000000000000000000000",
                Value(-power_of_two(63)),
            ),
            ("octal all bits", "01777777777777777777777", Value(-1.0)),
            ("octal overflow", "02000000000000000000000", Invalid),
            (
                "decimal signed maximum",
                "9223372036854775807",
                Value(power_of_two(63)),
            ),
            (
                "decimal beyond signed maximum",
                "9223372036854775808",
                Value(power_of_two(63)),
            ),
            (
                "decimal unsigned maximum",
                "18446744073709551615",
                Value(power_of_two(64) - 2048.0),
            ),
            (
                "decimal negative unsigned maximum",
                "-18446744073709551615",
                Value(-(power_of_two(64) - 2048.0)),
            ),
            (
                "decimal large mantissa",
                "9223372036854777855",
                Value(power_of_two(63)),
            ),
            (
                "decimal negative large mantissa",
                "-9223372036854777855",
                Value(-power_of_two(63)),
            ),
            (
                "decimal signed minimum",
                "-9223372036854775808",
                Value(-power_of_two(63)),
            ),
            (
                "decimal beyond signed minimum",
                "-9223372036854775809",
                Value(-power_of_two(63)),
            ),
            (
                "decimal Int64 rounds to nearest",
                "9007199254740995",
                Value(9_007_199_254_740_996.0),
            ),
            (
                "decimal negative Int64 rounds to nearest",
                "-9007199254740995",
                Value(-9_007_199_254_740_996.0),
            ),
        ] {
            match expectation {
                Value(expected) => similar_asserts::assert_eq!(
                    actual: read_value_only(source),
                    expected: number(expected),
                    "{INTEGER_BOUNDARY_TABLE} {name}"
                ),
                Invalid => similar_asserts::assert_eq!(
                    actual: syntax_error(source).reason,
                    expected: Reason::InvalidNonDecimalInteger,
                    "{INTEGER_BOUNDARY_TABLE} {name}"
                ),
            }
        }
    }

    #[test]
    fn large_integer_float_boundary_table() {
        for (name, digits, expected) in [
            (
                "maximum finite",
                MAXIMUM_FINITE_DOUBLE_DECIMAL_DIGITS,
                f64::MAX,
            ),
            (
                "above maximum finite truncates",
                ONE_ABOVE_MAXIMUM_FINITE_DOUBLE_DECIMAL_DIGITS,
                f64::MAX,
            ),
            (
                "overflow",
                TWO_TO_THE_POWER_OF_1024_DECIMAL_DIGITS,
                f64::INFINITY,
            ),
        ] {
            similar_asserts::assert_eq!(
                actual: read_value_only(digits),
                expected: number(expected),
                "{LARGE_INTEGER_TABLE} {name}"
            );
            similar_asserts::assert_eq!(
                actual: read_value_only(&format!("-{digits}")),
                expected: number(-expected),
                "{LARGE_INTEGER_TABLE} negative {name}"
            );
        }
    }

    #[test]
    fn reading_reports_collisions_alongside_the_value() {
        let reading =
            read_loose_json(r#"{"a":1,"A":2}"#).unwrap_or_else(|failure| panic!("{failure:?}"));
        similar_asserts::assert_eq!(
            actual: reading.value,
            expected: object(vec![("A", number(2.0)), ("a", number(1.0))]),
        );
        similar_asserts::assert_eq!(
            actual: reading.member_collisions.len(),
            expected: 1,
        );
    }

    #[test]
    fn literals_end_at_closing_parenthesis_only_inside_constructors() {
        similar_asserts::assert_eq!(
            actual: read_loose_json("new Date(true)"),
            expected: Err(LooseJsonReadFailure::UnsupportedConstructor {
                member_collisions: Vec::new(),
                integer_negative_zero_seen: false,
            }),
        );
        similar_asserts::assert_eq!(
            actual: syntax_error("true)").reason,
            expected: Reason::InvalidCharacterAfterLiteral { found: ')' },
        );
    }

    #[test]
    fn whitespace_and_nul_between_tokens_are_skipped() {
        similar_asserts::assert_eq!(
            actual: read_value_only("\u{0}\u{a0} [\u{0}1\u{2003},\u{0}2]"),
            expected: array(vec![number(1.0), number(2.0)]),
        );
        similar_asserts::assert_eq!(
            actual: read_value_only("true\u{0}"),
            expected: RunnerExpressionValue::Boolean(true),
        );
    }

    #[test]
    fn line_comment_without_any_following_character_is_rejected_like_newtonsoft() {
        for source in ["//", " //", "\t//", "[//"] {
            similar_asserts::assert_eq!(
                actual: syntax_error(source).reason,
                expected: Reason::UnterminatedComment,
                "{source:?}"
            );
        }
        for (source, comment) in [("//\n", ""), ("// ", " "), ("//a", "a"), ("///", "/")] {
            similar_asserts::assert_eq!(
                actual: read_value_only(source),
                expected: text(comment),
                "{source:?}"
            );
        }
    }
}
