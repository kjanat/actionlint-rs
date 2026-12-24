use std::cmp::Ordering;

use crate::runner_values::loose_json_value::LooseJsonValue;
use crate::runner_values::number_coercion::coerce_to_number;
use crate::runner_values::ordinal_ignore_case::compare_ordinal_ignore_case;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComparisonOperator {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionComparison {
    Decided(bool),
    IdentityTrackingRequired,
}

pub fn is_truthy(value: &LooseJsonValue) -> bool {
    match value {
        LooseJsonValue::Null => false,
        LooseJsonValue::Boolean(boolean) => *boolean,
        LooseJsonValue::Number(number) => *number != 0.0 && !number.is_nan(),
        LooseJsonValue::String(text) => !text.is_empty(),
        LooseJsonValue::Array(_) | LooseJsonValue::Object(_) => true,
    }
}

fn compare_numbers(operator: ComparisonOperator, left: f64, right: f64) -> bool {
    match operator {
        ComparisonOperator::Equal => left == right,
        ComparisonOperator::NotEqual => left != right,
        ComparisonOperator::Less => left < right,
        ComparisonOperator::LessOrEqual => left <= right,
        ComparisonOperator::Greater => left > right,
        ComparisonOperator::GreaterOrEqual => left >= right,
    }
}

fn ordering_as_number(ordering: Ordering) -> f64 {
    match ordering {
        Ordering::Less => -1.0,
        Ordering::Equal => 0.0,
        Ordering::Greater => 1.0,
    }
}

pub fn compare_condition_values(
    operator: ComparisonOperator,
    left: &LooseJsonValue,
    right: &LooseJsonValue,
) -> ConditionComparison {
    if let (LooseJsonValue::String(left_text), LooseJsonValue::String(right_text)) = (left, right) {
        let order = ordering_as_number(compare_ordinal_ignore_case(left_text, right_text));
        return ConditionComparison::Decided(compare_numbers(operator, order, 0.0));
    }
    if left.is_composite() && right.is_composite() {
        return ConditionComparison::IdentityTrackingRequired;
    }
    ConditionComparison::Decided(compare_numbers(
        operator,
        coerce_to_number(left),
        coerce_to_number(right),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner_values::loose_json_reader::read_loose_json;

    const RUNNER_COERCION_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/expression-results/2026-09-14.md#coercion-strings";
    const RUNNER_DECISION_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/expression-results/2026-09-14.md#decision-pitfalls";
    const RUNNER_COERCION_RECEIPTS: [(&str, ComparisonOperator, f64, bool); 156] = [
        ("0x1F", ComparisonOperator::Equal, 123.0, false),
        ("0x1F", ComparisonOperator::Equal, 15.0, false),
        ("0x1F", ComparisonOperator::Equal, 17.0, false),
        ("0x1F", ComparisonOperator::Equal, 31.0, true),
        ("0x1F", ComparisonOperator::Equal, 0.5, false),
        ("0x1F", ComparisonOperator::Equal, f64::INFINITY, false),
        ("0x1F", ComparisonOperator::Equal, f64::NAN, false),
        ("0x1F", ComparisonOperator::Equal, 1.0, false),
        ("0x1F", ComparisonOperator::Equal, 0.0, false),
        ("0x1F", ComparisonOperator::Greater, 30.0, true),
        ("0x1F", ComparisonOperator::Less, 32.0, true),
        ("0x1F", ComparisonOperator::NotEqual, f64::NAN, true),
        ("017", ComparisonOperator::Equal, 123.0, false),
        ("017", ComparisonOperator::Equal, 15.0, false),
        ("017", ComparisonOperator::Equal, 17.0, true),
        ("017", ComparisonOperator::Equal, 31.0, false),
        ("017", ComparisonOperator::Equal, 0.5, false),
        ("017", ComparisonOperator::Equal, f64::INFINITY, false),
        ("017", ComparisonOperator::Equal, f64::NAN, false),
        ("017", ComparisonOperator::Equal, 1.0, false),
        ("017", ComparisonOperator::Equal, 0.0, false),
        ("017", ComparisonOperator::Greater, 30.0, false),
        ("017", ComparisonOperator::Less, 32.0, true),
        ("017", ComparisonOperator::NotEqual, f64::NAN, true),
        ("0o17", ComparisonOperator::Equal, 123.0, false),
        ("0o17", ComparisonOperator::Equal, 15.0, true),
        ("0o17", ComparisonOperator::Equal, 17.0, false),
        ("0o17", ComparisonOperator::Equal, 31.0, false),
        ("0o17", ComparisonOperator::Equal, 0.5, false),
        ("0o17", ComparisonOperator::Equal, f64::INFINITY, false),
        ("0o17", ComparisonOperator::Equal, f64::NAN, false),
        ("0o17", ComparisonOperator::Equal, 1.0, false),
        ("0o17", ComparisonOperator::Equal, 0.0, false),
        ("0o17", ComparisonOperator::Greater, 30.0, false),
        ("0o17", ComparisonOperator::Less, 32.0, true),
        ("0o17", ComparisonOperator::NotEqual, f64::NAN, true),
        ("Infinity", ComparisonOperator::Equal, 123.0, false),
        ("Infinity", ComparisonOperator::Equal, 15.0, false),
        ("Infinity", ComparisonOperator::Equal, 17.0, false),
        ("Infinity", ComparisonOperator::Equal, 31.0, false),
        ("Infinity", ComparisonOperator::Equal, 0.5, false),
        ("Infinity", ComparisonOperator::Equal, f64::INFINITY, true),
        ("Infinity", ComparisonOperator::Equal, f64::NAN, false),
        ("Infinity", ComparisonOperator::Equal, 1.0, false),
        ("Infinity", ComparisonOperator::Equal, 0.0, false),
        ("Infinity", ComparisonOperator::Greater, 30.0, true),
        ("Infinity", ComparisonOperator::Less, 32.0, false),
        ("Infinity", ComparisonOperator::NotEqual, f64::NAN, true),
        ("NaN", ComparisonOperator::Equal, 123.0, false),
        ("NaN", ComparisonOperator::Equal, 15.0, false),
        ("NaN", ComparisonOperator::Equal, 17.0, false),
        ("NaN", ComparisonOperator::Equal, 31.0, false),
        ("NaN", ComparisonOperator::Equal, 0.5, false),
        ("NaN", ComparisonOperator::Equal, f64::INFINITY, false),
        ("NaN", ComparisonOperator::Equal, f64::NAN, false),
        ("NaN", ComparisonOperator::Equal, 1.0, false),
        ("NaN", ComparisonOperator::Equal, 0.0, false),
        ("NaN", ComparisonOperator::Greater, 30.0, false),
        ("NaN", ComparisonOperator::Less, 32.0, false),
        ("NaN", ComparisonOperator::NotEqual, f64::NAN, true),
        ("31", ComparisonOperator::Equal, 123.0, false),
        ("31", ComparisonOperator::Equal, 15.0, false),
        ("31", ComparisonOperator::Equal, 17.0, false),
        ("31", ComparisonOperator::Equal, 31.0, true),
        ("31", ComparisonOperator::Equal, 0.5, false),
        ("31", ComparisonOperator::Equal, f64::INFINITY, false),
        ("31", ComparisonOperator::Equal, f64::NAN, false),
        ("31", ComparisonOperator::Equal, 1.0, false),
        ("31", ComparisonOperator::Equal, 0.0, false),
        ("31", ComparisonOperator::Greater, 30.0, true),
        ("31", ComparisonOperator::Less, 32.0, true),
        ("31", ComparisonOperator::NotEqual, f64::NAN, true),
        ("", ComparisonOperator::Equal, 123.0, false),
        ("", ComparisonOperator::Equal, 15.0, false),
        ("", ComparisonOperator::Equal, 17.0, false),
        ("", ComparisonOperator::Equal, 31.0, false),
        ("", ComparisonOperator::Equal, 0.5, false),
        ("", ComparisonOperator::Equal, f64::INFINITY, false),
        ("", ComparisonOperator::Equal, f64::NAN, false),
        ("", ComparisonOperator::Equal, 1.0, false),
        ("", ComparisonOperator::Equal, 0.0, true),
        ("", ComparisonOperator::Greater, 30.0, false),
        ("", ComparisonOperator::Less, 32.0, true),
        ("", ComparisonOperator::NotEqual, f64::NAN, true),
        (" ", ComparisonOperator::Equal, 123.0, false),
        (" ", ComparisonOperator::Equal, 15.0, false),
        (" ", ComparisonOperator::Equal, 17.0, false),
        (" ", ComparisonOperator::Equal, 31.0, false),
        (" ", ComparisonOperator::Equal, 0.5, false),
        (" ", ComparisonOperator::Equal, f64::INFINITY, false),
        (" ", ComparisonOperator::Equal, f64::NAN, false),
        (" ", ComparisonOperator::Equal, 1.0, false),
        (" ", ComparisonOperator::Equal, 0.0, true),
        (" ", ComparisonOperator::Greater, 30.0, false),
        (" ", ComparisonOperator::Less, 32.0, true),
        (" ", ComparisonOperator::NotEqual, f64::NAN, true),
        ("+1", ComparisonOperator::Equal, 123.0, false),
        ("+1", ComparisonOperator::Equal, 15.0, false),
        ("+1", ComparisonOperator::Equal, 17.0, false),
        ("+1", ComparisonOperator::Equal, 31.0, false),
        ("+1", ComparisonOperator::Equal, 0.5, false),
        ("+1", ComparisonOperator::Equal, f64::INFINITY, false),
        ("+1", ComparisonOperator::Equal, f64::NAN, false),
        ("+1", ComparisonOperator::Equal, 1.0, true),
        ("+1", ComparisonOperator::Equal, 0.0, false),
        ("+1", ComparisonOperator::Greater, 30.0, false),
        ("+1", ComparisonOperator::Less, 32.0, true),
        ("+1", ComparisonOperator::NotEqual, f64::NAN, true),
        (".5", ComparisonOperator::Equal, 123.0, false),
        (".5", ComparisonOperator::Equal, 15.0, false),
        (".5", ComparisonOperator::Equal, 17.0, false),
        (".5", ComparisonOperator::Equal, 31.0, false),
        (".5", ComparisonOperator::Equal, 0.5, true),
        (".5", ComparisonOperator::Equal, f64::INFINITY, false),
        (".5", ComparisonOperator::Equal, f64::NAN, false),
        (".5", ComparisonOperator::Equal, 1.0, false),
        (".5", ComparisonOperator::Equal, 0.0, false),
        (".5", ComparisonOperator::Greater, 30.0, false),
        (".5", ComparisonOperator::Less, 32.0, true),
        (".5", ComparisonOperator::NotEqual, f64::NAN, true),
        ("1.", ComparisonOperator::Equal, 123.0, false),
        ("1.", ComparisonOperator::Equal, 15.0, false),
        ("1.", ComparisonOperator::Equal, 17.0, false),
        ("1.", ComparisonOperator::Equal, 31.0, false),
        ("1.", ComparisonOperator::Equal, 0.5, false),
        ("1.", ComparisonOperator::Equal, f64::INFINITY, false),
        ("1.", ComparisonOperator::Equal, f64::NAN, false),
        ("1.", ComparisonOperator::Equal, 1.0, true),
        ("1.", ComparisonOperator::Equal, 0.0, false),
        ("1.", ComparisonOperator::Greater, 30.0, false),
        ("1.", ComparisonOperator::Less, 32.0, true),
        ("1.", ComparisonOperator::NotEqual, f64::NAN, true),
        ("0123", ComparisonOperator::Equal, 123.0, true),
        ("0123", ComparisonOperator::Equal, 15.0, false),
        ("0123", ComparisonOperator::Equal, 17.0, false),
        ("0123", ComparisonOperator::Equal, 31.0, false),
        ("0123", ComparisonOperator::Equal, 0.5, false),
        ("0123", ComparisonOperator::Equal, f64::INFINITY, false),
        ("0123", ComparisonOperator::Equal, f64::NAN, false),
        ("0123", ComparisonOperator::Equal, 1.0, false),
        ("0123", ComparisonOperator::Equal, 0.0, false),
        ("0123", ComparisonOperator::Greater, 30.0, true),
        ("0123", ComparisonOperator::Less, 32.0, false),
        ("0123", ComparisonOperator::NotEqual, f64::NAN, true),
        ("1e309", ComparisonOperator::Equal, 123.0, false),
        ("1e309", ComparisonOperator::Equal, 15.0, false),
        ("1e309", ComparisonOperator::Equal, 17.0, false),
        ("1e309", ComparisonOperator::Equal, 31.0, false),
        ("1e309", ComparisonOperator::Equal, 0.5, false),
        ("1e309", ComparisonOperator::Equal, f64::INFINITY, true),
        ("1e309", ComparisonOperator::Equal, f64::NAN, false),
        ("1e309", ComparisonOperator::Equal, 1.0, false),
        ("1e309", ComparisonOperator::Equal, 0.0, false),
        ("1e309", ComparisonOperator::Greater, 30.0, true),
        ("1e309", ComparisonOperator::Less, 32.0, false),
        ("1e309", ComparisonOperator::NotEqual, f64::NAN, true),
    ];

    fn string(text: &str) -> LooseJsonValue {
        LooseJsonValue::String(text.to_owned())
    }

    fn decided(
        operator: ComparisonOperator,
        left: &LooseJsonValue,
        right: &LooseJsonValue,
    ) -> Option<bool> {
        match compare_condition_values(operator, left, right) {
            ConditionComparison::Decided(outcome) => Some(outcome),
            ConditionComparison::IdentityTrackingRequired => None,
        }
    }

    fn read_value(source: &str) -> LooseJsonValue {
        match read_loose_json(source) {
            Ok(reading) => reading.value,
            Err(failure) => panic!("{source:?}: {failure:?}"),
        }
    }

    #[test]
    fn runner_string_to_number_comparison_receipts() {
        for (raw, operator, number, expected) in RUNNER_COERCION_RECEIPTS {
            similar_asserts::assert_eq!(
                actual: decided(operator, &string(raw), &LooseJsonValue::Number(number)),
                expected: Some(expected),
                "{RUNNER_COERCION_TABLE} {raw:?} {operator:?} {number}"
            );
        }
    }

    #[test]
    fn runner_decision_pitfall_receipts() {
        let admin = string("admin");
        similar_asserts::assert_eq!(
            actual: decided(ComparisonOperator::Equal, &string("ADMIN"), &admin),
            expected: Some(true),
            "{RUNNER_DECISION_TABLE}"
        );
        let missing = LooseJsonValue::Null;
        for (right, expected) in [
            (LooseJsonValue::Boolean(false), true),
            (LooseJsonValue::Number(0.0), true),
            (string(""), true),
            (string("0"), true),
            (LooseJsonValue::Boolean(true), false),
            (LooseJsonValue::Number(1.0), false),
        ] {
            similar_asserts::assert_eq!(
                actual: decided(ComparisonOperator::Equal, &missing, &right),
                expected: Some(expected),
                "{RUNNER_DECISION_TABLE} {right:?}"
            );
        }
        let not_a_number = LooseJsonValue::Number(f64::NAN);
        let limit = LooseJsonValue::Number(100.0);
        similar_asserts::assert_eq!(
            actual: decided(ComparisonOperator::Greater, &not_a_number, &limit),
            expected: Some(false),
            "{RUNNER_DECISION_TABLE}"
        );
        similar_asserts::assert_eq!(
            actual: decided(ComparisonOperator::LessOrEqual, &not_a_number, &limit),
            expected: Some(false)
        );
        similar_asserts::assert_eq!(
            actual: decided(ComparisonOperator::NotEqual, &not_a_number, &not_a_number),
            expected: Some(true)
        );
        similar_asserts::assert_eq!(
            actual: decided(
                ComparisonOperator::Equal,
                &read_value("9007199254740993"),
                &read_value("9007199254740992")
            ),
            expected: Some(true),
            "{RUNNER_DECISION_TABLE}"
        );
        similar_asserts::assert_eq!(
            actual: decided(
                ComparisonOperator::Equal,
                &string("017"),
                &read_value("017")
            ),
            expected: Some(false),
            "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/expression-behavior.md#the-same-digits-can-mean-different-numbers"
        );
    }

    #[test]
    fn string_pairs_compare_case_insensitively_in_scalar_value_order() {
        for (operator, left, right, expected) in [
            (ComparisonOperator::Equal, "a", "A", true),
            (ComparisonOperator::NotEqual, "a", "A", false),
            (ComparisonOperator::Less, "a", "B", true),
            (ComparisonOperator::LessOrEqual, "b", "B", true),
            (ComparisonOperator::Greater, "b", "A", true),
            (ComparisonOperator::GreaterOrEqual, "a", "B", false),
            (ComparisonOperator::Less, "10", "9", true),
            (ComparisonOperator::Equal, "1", "01", false),
            (ComparisonOperator::Greater, "\u{10000}", "\u{ff61}", true),
            (ComparisonOperator::Less, "\u{10000}", "\u{ff61}", false),
        ] {
            similar_asserts::assert_eq!(
                actual: decided(operator, &string(left), &string(right)),
                expected: Some(expected),
                "{left:?} {operator:?} {right:?}"
            );
        }
    }

    #[test]
    fn two_composites_need_identity_tracking_and_one_composite_coerces_to_not_a_number() {
        let array = LooseJsonValue::Array(Vec::new());
        let object = LooseJsonValue::Object(Default::default());
        for operator in [
            ComparisonOperator::Equal,
            ComparisonOperator::NotEqual,
            ComparisonOperator::Less,
        ] {
            similar_asserts::assert_eq!(actual: decided(operator, &array, &object), expected: None);
            similar_asserts::assert_eq!(actual: decided(operator, &array, &array), expected: None);
        }
        for composite in [&array, &object] {
            for primitive in [
                LooseJsonValue::Null,
                LooseJsonValue::Boolean(false),
                LooseJsonValue::Number(0.0),
                string(""),
            ] {
                similar_asserts::assert_eq!(
                    actual: decided(ComparisonOperator::Equal, composite, &primitive),
                    expected: Some(false)
                );
                similar_asserts::assert_eq!(
                    actual: decided(ComparisonOperator::NotEqual, &primitive, composite),
                    expected: Some(true)
                );
                similar_asserts::assert_eq!(
                    actual: decided(ComparisonOperator::GreaterOrEqual, composite, &primitive),
                    expected: Some(false)
                );
            }
        }
    }

    #[test]
    fn mixed_primitives_compare_as_numbers() {
        for (operator, left, right, expected) in [
            (
                ComparisonOperator::Equal,
                LooseJsonValue::Boolean(true),
                LooseJsonValue::Number(1.0),
                true,
            ),
            (
                ComparisonOperator::Equal,
                LooseJsonValue::Boolean(true),
                string("1"),
                true,
            ),
            (
                ComparisonOperator::Equal,
                LooseJsonValue::Null,
                LooseJsonValue::Null,
                true,
            ),
            (
                ComparisonOperator::Less,
                LooseJsonValue::Boolean(false),
                LooseJsonValue::Boolean(true),
                true,
            ),
            (
                ComparisonOperator::Equal,
                string("0"),
                LooseJsonValue::Boolean(false),
                true,
            ),
            (ComparisonOperator::Equal, string(""), string("0"), false),
            (
                ComparisonOperator::Equal,
                LooseJsonValue::Number(0.0),
                string("0"),
                true,
            ),
        ] {
            similar_asserts::assert_eq!(
                actual: decided(operator, &left, &right),
                expected: Some(expected),
                "{left:?} {operator:?} {right:?}"
            );
        }
    }

    #[test]
    fn truthiness_table() {
        for (value, expected) in [
            (LooseJsonValue::Null, false),
            (LooseJsonValue::Boolean(false), false),
            (LooseJsonValue::Boolean(true), true),
            (LooseJsonValue::Number(0.0), false),
            (LooseJsonValue::Number(-0.0), false),
            (LooseJsonValue::Number(f64::NAN), false),
            (LooseJsonValue::Number(1.0), true),
            (LooseJsonValue::Number(f64::NEG_INFINITY), true),
            (string(""), false),
            (string("0"), true),
            (string("false"), true),
            (LooseJsonValue::Array(Vec::new()), true),
            (LooseJsonValue::Object(Default::default()), true),
        ] {
            similar_asserts::assert_eq!(
                actual: is_truthy(&value),
                expected: expected,
                "{RUNNER_DECISION_TABLE} {value:?}"
            );
        }
    }
}
