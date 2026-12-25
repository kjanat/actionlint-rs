use crate::runner_values::runner_expression_value::RunnerExpressionValue;

const LARGEST_EXCLUSIVE_INTEGER_WITH_IDENTICAL_SPELLING: f64 = 1e15;

const SIGNIFICANT_DIGITS_OF_A_YAML_NUMBER: usize = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StringConversion {
    Determined(String),
    Undetermined,
}

fn spell_integer_valued_number(number: f64) -> StringConversion {
    let spelling_is_identical_across_runner_formats = number.abs()
        < LARGEST_EXCLUSIVE_INTEGER_WITH_IDENTICAL_SPELLING
        && number.fract() == 0.0
        && !(number == 0.0 && number.is_sign_negative());
    if spelling_is_identical_across_runner_formats {
        StringConversion::Determined(format!("{number:.0}"))
    } else {
        StringConversion::Undetermined
    }
}

/// The text of a plain YAML number where GitHub expects a string, in the invariant .NET `"G15"`
/// format. A number that this format writes with an exponent, and a negative zero, give `None`.
///
/// - a workflow file: [`WorkflowParser` `NumberToken.cs`, line 30][workflow-number]
/// - an action manifest: [`DTObjectTemplating` `NumberToken.cs`, line 34][manifest-number]
///
/// [workflow-number]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/ObjectTemplating/Tokens/NumberToken.cs#L30
/// [manifest-number]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/DTObjectTemplating/ObjectTemplating/Tokens/NumberToken.cs#L34
pub fn runner_text_of_yaml_number(number: f64) -> Option<String> {
    if number == 0.0 && number.is_sign_negative() {
        return None;
    }
    let scientific = format!(
        "{number:.precision$e}",
        precision = SIGNIFICANT_DIGITS_OF_A_YAML_NUMBER - 1
    );
    let (_, exponent) = scientific.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let fixed_notation = number == 0.0 || (-4..15).contains(&exponent);
    let read: f64 = scientific.parse().ok()?;
    fixed_notation.then(|| format!("{read}"))
}

pub fn convert_to_predicate_string(value: &RunnerExpressionValue) -> StringConversion {
    match value {
        RunnerExpressionValue::String(text) => StringConversion::Determined(text.clone()),
        RunnerExpressionValue::Null => StringConversion::Determined(String::new()),
        RunnerExpressionValue::Boolean(boolean) => {
            StringConversion::Determined(boolean.to_string())
        }
        RunnerExpressionValue::Number(number) => spell_integer_valued_number(*number),
        RunnerExpressionValue::Array(_) | RunnerExpressionValue::Object(_) => {
            StringConversion::Undetermined
        }
    }
}

pub fn convert_to_join_string(value: &RunnerExpressionValue) -> StringConversion {
    match value {
        RunnerExpressionValue::String(text) => StringConversion::Determined(text.clone()),
        RunnerExpressionValue::Null => StringConversion::Determined(String::new()),
        RunnerExpressionValue::Boolean(boolean) => {
            StringConversion::Determined(boolean.to_string())
        }
        RunnerExpressionValue::Array(_) => StringConversion::Determined("Array".to_owned()),
        RunnerExpressionValue::Object(_) => StringConversion::Determined("Object".to_owned()),
        RunnerExpressionValue::Number(_) => StringConversion::Undetermined,
    }
}

pub fn convert_to_function_string(value: &RunnerExpressionValue) -> StringConversion {
    match convert_to_predicate_string(value) {
        StringConversion::Undetermined if value.is_composite() => convert_to_join_string(value),
        conversion @ (StringConversion::Determined(_) | StringConversion::Undetermined) => {
            conversion
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn determined(text: &str) -> StringConversion {
        StringConversion::Determined(text.to_owned())
    }

    fn string(text: &str) -> RunnerExpressionValue {
        RunnerExpressionValue::String(text.to_owned())
    }

    #[test]
    fn a_yaml_number_becomes_text_in_the_g15_format() {
        for (number, text) in [
            (3.10, Some("3.1")),
            (100.0, Some("100")),
            (0.0, Some("0")),
            (-1.5, Some("-1.5")),
            (0.1, Some("0.1")),
            (0.1 + 0.2, Some("0.3")),
            (0.000_10, Some("0.0001")),
            (0.000_010, None),
            (999_999_999_999_999.0, Some("999999999999999")),
            (1e15, None),
            (-0.0, None),
            (f64::NAN, None),
            (f64::INFINITY, None),
        ] {
            similar_asserts::assert_eq!(
                actual: runner_text_of_yaml_number(number).as_deref(),
                expected: text,
                "{number:?}"
            );
        }
    }

    #[test]
    fn predicate_string_table() {
        for (value, expected) in [
            (string("text"), determined("text")),
            (RunnerExpressionValue::Null, determined("")),
            (RunnerExpressionValue::Boolean(true), determined("true")),
            (RunnerExpressionValue::Boolean(false), determined("false")),
            (RunnerExpressionValue::Number(0.0), determined("0")),
            (
                RunnerExpressionValue::Number(-0.0),
                StringConversion::Undetermined,
            ),
            (RunnerExpressionValue::Number(31.0), determined("31")),
            (RunnerExpressionValue::Number(-5.0), determined("-5")),
            (
                RunnerExpressionValue::Number(999_999_999_999_999.0),
                determined("999999999999999"),
            ),
            (
                RunnerExpressionValue::Number(-999_999_999_999_999.0),
                determined("-999999999999999"),
            ),
            (
                RunnerExpressionValue::Number(1e15),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Number(1.5),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Number(0.1),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Number(f64::NAN),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Number(f64::INFINITY),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Number(f64::NEG_INFINITY),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Array(Vec::new()),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Object(Default::default()),
                StringConversion::Undetermined,
            ),
        ] {
            similar_asserts::assert_eq!(actual: convert_to_predicate_string(&value), expected: expected, "{value:?}");
        }
    }

    #[test]
    fn join_string_table() {
        for (value, expected) in [
            (string("text"), determined("text")),
            (RunnerExpressionValue::Null, determined("")),
            (RunnerExpressionValue::Boolean(true), determined("true")),
            (RunnerExpressionValue::Boolean(false), determined("false")),
            (
                RunnerExpressionValue::Array(vec![RunnerExpressionValue::Null]),
                determined("Array"),
            ),
            (
                RunnerExpressionValue::Object(Default::default()),
                determined("Object"),
            ),
            (
                RunnerExpressionValue::Number(31.0),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Number(-0.0),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Number(1.5),
                StringConversion::Undetermined,
            ),
        ] {
            similar_asserts::assert_eq!(actual: convert_to_join_string(&value), expected: expected, "{value:?}");
        }
    }

    #[test]
    fn function_string_table() {
        for (value, expected) in [
            (string("text"), determined("text")),
            (RunnerExpressionValue::Null, determined("")),
            (RunnerExpressionValue::Boolean(true), determined("true")),
            (RunnerExpressionValue::Number(31.0), determined("31")),
            (
                RunnerExpressionValue::Number(1.5),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Number(-0.0),
                StringConversion::Undetermined,
            ),
            (
                RunnerExpressionValue::Array(Vec::new()),
                determined("Array"),
            ),
            (
                RunnerExpressionValue::Object(Default::default()),
                determined("Object"),
            ),
        ] {
            similar_asserts::assert_eq!(actual: convert_to_function_string(&value), expected: expected, "{value:?}");
        }
    }
}
