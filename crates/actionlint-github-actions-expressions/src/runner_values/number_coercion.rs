use crate::runner_values::runner_expression_value::RunnerExpressionValue;

fn consists_of_decimal_digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_decimal_literal(text: &str) -> bool {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let mantissa_is_valid = match mantissa.split_once('.') {
        Some((integer, fraction)) => {
            consists_of_decimal_digits(integer)
                && consists_of_decimal_digits(fraction)
                && !(integer.is_empty() && fraction.is_empty())
        }
        None => !mantissa.is_empty() && consists_of_decimal_digits(mantissa),
    };
    let exponent_is_valid = exponent.is_none_or(|exponent| {
        let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        !digits.is_empty() && consists_of_decimal_digits(digits)
    });
    mantissa_is_valid && exponent_is_valid
}

fn parse_prefixed_radix_integer(text: &str) -> Option<f64> {
    let (radix, digits) = match (text.strip_prefix("0x"), text.strip_prefix("0o")) {
        (Some(digits), _) => (16, digits),
        (None, Some(digits)) => (8, digits),
        (None, None) => return None,
    };
    if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
        return None;
    }
    let unsigned = u32::from_str_radix(digits, radix).ok()?;
    Some(f64::from(i32::from_ne_bytes(unsigned.to_ne_bytes())))
}

pub fn parse_runner_number(text: &str) -> f64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    if trimmed.eq_ignore_ascii_case("infinity") || trimmed.eq_ignore_ascii_case("+infinity") {
        return f64::INFINITY;
    }
    if trimmed.eq_ignore_ascii_case("-infinity") {
        return f64::NEG_INFINITY;
    }
    if is_decimal_literal(trimmed) {
        return trimmed.parse::<f64>().unwrap_or(f64::NAN);
    }
    parse_prefixed_radix_integer(trimmed).unwrap_or(f64::NAN)
}

pub fn coerce_to_number(value: &RunnerExpressionValue) -> f64 {
    match value {
        RunnerExpressionValue::Null => 0.0,
        RunnerExpressionValue::Boolean(true) => 1.0,
        RunnerExpressionValue::Boolean(false) => 0.0,
        RunnerExpressionValue::Number(number) => *number,
        RunnerExpressionValue::String(text) => parse_runner_number(text),
        RunnerExpressionValue::Array(_) | RunnerExpressionValue::Object(_) => f64::NAN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORE_SCHEMA_NUMBER_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/yaml/codec/core_schema_number_test.go#L8";

    fn same_number(left: f64, right: f64) -> bool {
        left.to_bits() == right.to_bits() || (left.is_nan() && right.is_nan())
    }

    #[test]
    fn parse_runner_number_table() {
        for (text, expected) in [
            ("", 0.0),
            (" ", 0.0),
            ("\u{a0}\u{2003}\n", 0.0),
            ("42", 42.0),
            ("-7", -7.0),
            ("+1", 1.0),
            ("1.5e3", 1500.0),
            (".5", 0.5),
            (".5e1", 5.0),
            ("1.", 1.0),
            ("0123", 123.0),
            ("017", 17.0),
            ("1e+5", 100_000.0),
            ("1E-0", 1.0),
            ("1.0e+99", 1.0e99),
            ("  31  ", 31.0),
            ("\u{a0}31\u{2003}", 31.0),
            ("-0", -0.0),
            ("1e-400", 0.0),
            ("1e309", f64::INFINITY),
            ("-1e309", f64::NEG_INFINITY),
            ("0x10", 16.0),
            ("0x1F", 31.0),
            ("0xff", 255.0),
            ("0xFF", 255.0),
            ("0o17", 15.0),
            ("0x7fffffff", f64::from(i32::MAX)),
            ("0xffffffff", -1.0),
            ("0x80000000", f64::from(i32::MIN)),
            ("0o17777777777", f64::from(i32::MAX)),
            ("0o37777777777", -1.0),
            ("0x0000000000000001", 1.0),
            ("0x100000000", f64::NAN),
            ("0o40000000000", f64::NAN),
            ("0x", f64::NAN),
            ("0o", f64::NAN),
            ("0xG", f64::NAN),
            ("0o8", f64::NAN),
            ("0x+1", f64::NAN),
            ("0X1F", f64::NAN),
            ("0O17", f64::NAN),
            ("0b1", f64::NAN),
            ("0b101", f64::NAN),
            ("1_000", f64::NAN),
            ("text", f64::NAN),
            ("1e", f64::NAN),
            ("1e+", f64::NAN),
            ("1e5e5", f64::NAN),
            ("e5", f64::NAN),
            (".", f64::NAN),
            ("+", f64::NAN),
            ("-", f64::NAN),
            ("--1", f64::NAN),
            ("+-1", f64::NAN),
            ("1.2.3", f64::NAN),
            ("1 2", f64::NAN),
            ("inf", f64::NAN),
            ("nan", f64::NAN),
            ("NaN", f64::NAN),
            (".NaN", f64::NAN),
            (".Inf", f64::NAN),
            ("Infinity", f64::INFINITY),
            ("infinity", f64::INFINITY),
            ("+INFINITY", f64::INFINITY),
            ("-infinity", f64::NEG_INFINITY),
            ("-Infinity", f64::NEG_INFINITY),
            ("+-Infinity", f64::NAN),
            ("Infinit\u{131}", f64::NAN),
        ] {
            assert!(
                same_number(parse_runner_number(text), expected),
                "{CORE_SCHEMA_NUMBER_TABLE} {text:?}: got {}, want {expected}",
                parse_runner_number(text)
            );
        }
    }

    #[test]
    fn coerce_to_number_table() {
        for (value, expected) in [
            (RunnerExpressionValue::Null, 0.0),
            (RunnerExpressionValue::Boolean(true), 1.0),
            (RunnerExpressionValue::Boolean(false), 0.0),
            (RunnerExpressionValue::Number(2.5), 2.5),
            (RunnerExpressionValue::Number(f64::NAN), f64::NAN),
            (RunnerExpressionValue::String("0x1F".to_owned()), 31.0),
            (RunnerExpressionValue::String("text".to_owned()), f64::NAN),
            (RunnerExpressionValue::Array(Vec::new()), f64::NAN),
            (RunnerExpressionValue::Object(Default::default()), f64::NAN),
        ] {
            assert!(
                same_number(coerce_to_number(&value), expected),
                "{value:?}: got {}, want {expected}",
                coerce_to_number(&value)
            );
        }
    }
}
