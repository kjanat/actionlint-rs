use std::fmt;

use crate::runner_values::RunnerExpressionValue;
use crate::runner_values::ordinal_ignore_case_key;
use crate::shared_sorted_map::Entries;
use crate::shared_sorted_map::SharedSortedMap;

#[derive(Debug, Clone, PartialEq)]
pub enum ValueType {
    Any,
    Null,
    Boolean,
    Number,
    String,
    Array(ArrayType),
    Object(ObjectType),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArrayOrigin {
    ArrayValue,
    ObjectFilter,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArrayType {
    element: Box<ValueType>,
    origin: ArrayOrigin,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OtherProperties {
    Rejected,
    Undocumented,
    Typed(Box<ValueType>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObjectProperty {
    pub spelling: String,
    pub value_type: ValueType,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObjectType {
    properties: SharedSortedMap<ObjectProperty>,
    other_properties: OtherProperties,
}

/// The properties of an object, with the names that start the same next to each other.
pub struct ObjectProperties<'object> {
    by_name: Entries<'object, ObjectProperty>,
}

impl<'object> Iterator for ObjectProperties<'object> {
    type Item = &'object ObjectProperty;

    fn next(&mut self) -> Option<Self::Item> {
        self.by_name.next().map(|(_, property)| property)
    }

    fn fold<Folded, Add>(self, start: Folded, mut add: Add) -> Folded
    where
        Add: FnMut(Folded, Self::Item) -> Folded,
    {
        self.by_name
            .fold(start, |folded, (_, property)| add(folded, property))
    }
}

impl ObjectProperties<'_> {
    /// Skips the properties that come next and whose name has the same first characters as the
    /// one before them in any case, without a look at each of them.
    pub fn skip_names_with_the_same_first_characters(&mut self, character_count: usize) {
        self.by_name
            .skip_keys_with_the_same_first_characters(character_count);
    }
}

impl ArrayType {
    pub fn new(element: ValueType, origin: ArrayOrigin) -> Self {
        Self {
            element: Box::new(element),
            origin,
        }
    }

    pub fn element(&self) -> &ValueType {
        &self.element
    }

    pub fn origin(&self) -> ArrayOrigin {
        self.origin
    }
}

impl ObjectType {
    pub fn strict() -> Self {
        Self {
            properties: SharedSortedMap::default(),
            other_properties: OtherProperties::Rejected,
        }
    }

    pub fn documented_properties_only() -> Self {
        Self {
            properties: SharedSortedMap::default(),
            other_properties: OtherProperties::Undocumented,
        }
    }

    pub fn loose() -> Self {
        Self::map_of(ValueType::Any)
    }

    pub fn map_of(value_type: ValueType) -> Self {
        Self {
            properties: SharedSortedMap::default(),
            other_properties: OtherProperties::Typed(Box::new(value_type)),
        }
    }

    pub fn with_property(mut self, spelling: &str, value_type: ValueType) -> Self {
        self.properties.insert(
            ordinal_ignore_case_key(spelling),
            ObjectProperty {
                spelling: spelling.to_owned(),
                value_type,
            },
        );
        self
    }

    pub fn with_properties<'spelling>(
        self,
        properties: impl IntoIterator<Item = (&'spelling str, ValueType)>,
    ) -> Self {
        properties
            .into_iter()
            .fold(self, |object, (spelling, value_type)| {
                object.with_property(spelling, value_type)
            })
    }

    pub fn property(&self, spelling: &str) -> Option<&ObjectProperty> {
        self.properties.get(&ordinal_ignore_case_key(spelling))
    }

    pub fn properties(&self) -> ObjectProperties<'_> {
        ObjectProperties {
            by_name: self.properties.iter(),
        }
    }

    pub fn other_properties(&self) -> &OtherProperties {
        &self.other_properties
    }

    pub fn into_value_type(self) -> ValueType {
        ValueType::Object(self)
    }

    pub fn merged_with(&self, other: &Self) -> Self {
        let other_properties = match (&self.other_properties, &other.other_properties) {
            (OtherProperties::Rejected, OtherProperties::Rejected) => OtherProperties::Rejected,
            (OtherProperties::Typed(left), OtherProperties::Typed(right)) => {
                OtherProperties::Typed(Box::new(left.merged_with(right)))
            }
            (
                OtherProperties::Typed(typed),
                OtherProperties::Rejected | OtherProperties::Undocumented,
            )
            | (
                OtherProperties::Rejected | OtherProperties::Undocumented,
                OtherProperties::Typed(typed),
            ) => OtherProperties::Typed(typed.clone()),
            (
                OtherProperties::Undocumented,
                OtherProperties::Rejected | OtherProperties::Undocumented,
            )
            | (OtherProperties::Rejected, OtherProperties::Undocumented) => {
                OtherProperties::Undocumented
            }
        };
        let mut properties = self.properties.clone();
        if self.properties.is_an_unchanged_copy_of(&other.properties) {
            return Self {
                properties,
                other_properties,
            };
        }
        for (key, property) in other.properties.iter() {
            let merged = match self.properties.get(key) {
                Some(existing) => ObjectProperty {
                    spelling: existing.spelling.clone(),
                    value_type: existing.value_type.merged_with(&property.value_type),
                },
                None => property.clone(),
            };
            properties.insert(key.to_owned(), merged);
        }
        Self {
            properties,
            other_properties,
        }
    }
}

impl ValueType {
    pub fn array_of(element: Self) -> Self {
        Self::Array(ArrayType::new(element, ArrayOrigin::ArrayValue))
    }

    pub fn filtered_array_of(element: Self) -> Self {
        Self::Array(ArrayType::new(element, ArrayOrigin::ObjectFilter))
    }

    pub fn merged_with(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Null, Self::Null) => Self::Null,
            (Self::Boolean, Self::Boolean) => Self::Boolean,
            (Self::Number, Self::Number) => Self::Number,
            (Self::String, Self::String) => Self::String,
            (Self::Array(left), Self::Array(right)) => Self::Array(ArrayType::new(
                left.element.merged_with(&right.element),
                if left.origin == right.origin {
                    left.origin
                } else {
                    ArrayOrigin::ArrayValue
                },
            )),
            (Self::Object(left), Self::Object(right)) => Self::Object(left.merged_with(right)),
            _ => Self::Any,
        }
    }

    pub fn of_json_value(value: &RunnerExpressionValue) -> Self {
        match value {
            RunnerExpressionValue::Null => Self::Null,
            RunnerExpressionValue::Boolean(_) => Self::Boolean,
            RunnerExpressionValue::Number(_) => Self::Number,
            RunnerExpressionValue::String(_) => Self::String,
            RunnerExpressionValue::Array(items) => {
                let element = items
                    .iter()
                    .map(Self::of_json_value)
                    .reduce(|merged, item| merged.merged_with(&item))
                    .unwrap_or(Self::Any);
                Self::array_of(element)
            }
            RunnerExpressionValue::Object(members) => Self::Object(
                members
                    .iter()
                    .fold(ObjectType::strict(), |object, (name, member)| {
                        object.with_property(name, Self::of_json_value(member))
                    }),
            ),
        }
    }
}

impl fmt::Display for ValueType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Any => formatter.write_str("any"),
            Self::Null => formatter.write_str("null"),
            Self::Boolean => formatter.write_str("bool"),
            Self::Number => formatter.write_str("number"),
            Self::String => formatter.write_str("string"),
            Self::Array(array) => write!(formatter, "array<{}>", array.element),
            Self::Object(object) => object.fmt(formatter),
        }
    }
}

impl fmt::Display for ObjectType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.other_properties {
            OtherProperties::Typed(value_type) if self.properties.is_empty() => {
                if **value_type == ValueType::Any {
                    formatter.write_str("object")
                } else {
                    write!(formatter, "{{string => {value_type}}}")
                }
            }
            OtherProperties::Undocumented => formatter.write_str("object"),
            OtherProperties::Typed(_) | OtherProperties::Rejected => {
                formatter.write_str("{")?;
                for (index, property) in self.properties().enumerate() {
                    if index > 0 {
                        formatter.write_str("; ")?;
                    }
                    write!(formatter, "{}: {}", property.spelling, property.value_type)?;
                }
                if let OtherProperties::Typed(value_type) = &self.other_properties {
                    write!(formatter, "; string => {value_type}")?;
                }
                formatter.write_str("}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_merged_with_a_copy_keeps_its_properties_without_a_merge_of_each() {
        let repository = ObjectType::strict().with_properties([
            ("name", ValueType::String),
            ("owner", ObjectType::loose().into_value_type()),
            ("topics", ValueType::array_of(ValueType::Any)),
        ]);
        let merged = repository.merged_with(&repository.clone());
        similar_asserts::assert_eq!(actual: &merged, expected: &repository);
        similar_asserts::assert_eq!(
            actual: merged.properties.is_an_unchanged_copy_of(&repository.properties),
            expected: true
        );
        let with_the_same_text = repository.clone().with_property("name", ValueType::String);
        similar_asserts::assert_eq!(
            actual: repository.merged_with(&with_the_same_text),
            expected: repository
        );
    }
}
