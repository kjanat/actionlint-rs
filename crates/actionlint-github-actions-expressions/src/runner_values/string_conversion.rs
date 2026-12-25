use crate::runner_values::runner_expression_value::RunnerExpressionValue;

const LARGEST_EXCLUSIVE_INTEGER_WITH_IDENTICAL_SPELLING: f64 = 1e15;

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
