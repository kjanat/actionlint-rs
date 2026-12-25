use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum RunnerExpressionValue {
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Array(Vec<RunnerExpressionValue>),
    Object(BTreeMap<String, RunnerExpressionValue>),
}

impl RunnerExpressionValue {
    pub fn is_composite(&self) -> bool {
        matches!(self, Self::Array(_) | Self::Object(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_arrays_and_objects_are_composite() {
        for (value, composite) in [
            (RunnerExpressionValue::Null, false),
            (RunnerExpressionValue::Boolean(true), false),
            (RunnerExpressionValue::Number(1.0), false),
            (RunnerExpressionValue::String(String::new()), false),
            (RunnerExpressionValue::Array(Vec::new()), true),
            (RunnerExpressionValue::Object(BTreeMap::new()), true),
        ] {
            similar_asserts::assert_eq!(actual: value.is_composite(), expected: composite, "{value:?}");
        }
    }
}
