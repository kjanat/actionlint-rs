use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum LooseJsonValue {
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Array(Vec<LooseJsonValue>),
    Object(BTreeMap<String, LooseJsonValue>),
}

impl LooseJsonValue {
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
            (LooseJsonValue::Null, false),
            (LooseJsonValue::Boolean(true), false),
            (LooseJsonValue::Number(1.0), false),
            (LooseJsonValue::String(String::new()), false),
            (LooseJsonValue::Array(Vec::new()), true),
            (LooseJsonValue::Object(BTreeMap::new()), true),
        ] {
            similar_asserts::assert_eq!(actual: value.is_composite(), expected: composite, "{value:?}");
        }
    }
}
