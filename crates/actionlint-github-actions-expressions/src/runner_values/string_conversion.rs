use crate::runner_values::loose_json_value::LooseJsonValue;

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

pub fn convert_to_predicate_string(value: &LooseJsonValue) -> StringConversion {
    match value {
        LooseJsonValue::String(text) => StringConversion::Determined(text.clone()),
        LooseJsonValue::Null => StringConversion::Determined(String::new()),
        LooseJsonValue::Boolean(boolean) => StringConversion::Determined(boolean.to_string()),
        LooseJsonValue::Number(number) => spell_integer_valued_number(*number),
        LooseJsonValue::Array(_) | LooseJsonValue::Object(_) => StringConversion::Undetermined,
    }
}

pub fn convert_to_join_string(value: &LooseJsonValue) -> StringConversion {
    match value {
        LooseJsonValue::String(text) => StringConversion::Determined(text.clone()),
        LooseJsonValue::Null => StringConversion::Determined(String::new()),
        LooseJsonValue::Boolean(boolean) => StringConversion::Determined(boolean.to_string()),
        LooseJsonValue::Array(_) => StringConversion::Determined("Array".to_owned()),
        LooseJsonValue::Object(_) => StringConversion::Determined("Object".to_owned()),
        LooseJsonValue::Number(_) => StringConversion::Undetermined,
    }
}

pub fn convert_to_function_string(value: &LooseJsonValue) -> StringConversion {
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

    fn string(text: &str) -> LooseJsonValue {
        LooseJsonValue::String(text.to_owned())
    }

    #[test]
    fn predicate_string_table() {
        for (value, expected) in [
            (string("text"), determined("text")),
            (LooseJsonValue::Null, determined("")),
            (LooseJsonValue::Boolean(true), determined("true")),
            (LooseJsonValue::Boolean(false), determined("false")),
            (LooseJsonValue::Number(0.0), determined("0")),
            (LooseJsonValue::Number(-0.0), StringConversion::Undetermined),
            (LooseJsonValue::Number(31.0), determined("31")),
            (LooseJsonValue::Number(-5.0), determined("-5")),
            (
                LooseJsonValue::Number(999_999_999_999_999.0),
                determined("999999999999999"),
            ),
            (
                LooseJsonValue::Number(-999_999_999_999_999.0),
                determined("-999999999999999"),
            ),
            (LooseJsonValue::Number(1e15), StringConversion::Undetermined),
            (LooseJsonValue::Number(1.5), StringConversion::Undetermined),
            (LooseJsonValue::Number(0.1), StringConversion::Undetermined),
            (
                LooseJsonValue::Number(f64::NAN),
                StringConversion::Undetermined,
            ),
            (
                LooseJsonValue::Number(f64::INFINITY),
                StringConversion::Undetermined,
            ),
            (
                LooseJsonValue::Number(f64::NEG_INFINITY),
                StringConversion::Undetermined,
            ),
            (
                LooseJsonValue::Array(Vec::new()),
                StringConversion::Undetermined,
            ),
            (
                LooseJsonValue::Object(Default::default()),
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
            (LooseJsonValue::Null, determined("")),
            (LooseJsonValue::Boolean(true), determined("true")),
            (LooseJsonValue::Boolean(false), determined("false")),
            (
                LooseJsonValue::Array(vec![LooseJsonValue::Null]),
                determined("Array"),
            ),
            (
                LooseJsonValue::Object(Default::default()),
                determined("Object"),
            ),
            (LooseJsonValue::Number(31.0), StringConversion::Undetermined),
            (LooseJsonValue::Number(-0.0), StringConversion::Undetermined),
            (LooseJsonValue::Number(1.5), StringConversion::Undetermined),
        ] {
            similar_asserts::assert_eq!(actual: convert_to_join_string(&value), expected: expected, "{value:?}");
        }
    }

    #[test]
    fn function_string_table() {
        for (value, expected) in [
            (string("text"), determined("text")),
            (LooseJsonValue::Null, determined("")),
            (LooseJsonValue::Boolean(true), determined("true")),
            (LooseJsonValue::Number(31.0), determined("31")),
            (LooseJsonValue::Number(1.5), StringConversion::Undetermined),
            (LooseJsonValue::Number(-0.0), StringConversion::Undetermined),
            (LooseJsonValue::Array(Vec::new()), determined("Array")),
            (
                LooseJsonValue::Object(Default::default()),
                determined("Object"),
            ),
        ] {
            similar_asserts::assert_eq!(actual: convert_to_function_string(&value), expected: expected, "{value:?}");
        }
    }
}
