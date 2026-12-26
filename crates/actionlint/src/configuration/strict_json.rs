use std::fmt;

use serde::de::Deserialize;
use serde::de::Deserializer;
use serde::de::MapAccess;
use serde::de::SeqAccess;
use serde::de::Visitor;

/// A JSON value that keeps every member of an object in order, so a repeated member name stays
/// visible.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum JsonNode {
    Null,
    Boolean(bool),
    Number,
    Text(String),
    List(Vec<JsonNode>),
    Object(Vec<(String, JsonNode)>),
}

impl JsonNode {
    fn kind(&self) -> JsonKind {
        match self {
            Self::Null => JsonKind::Null,
            Self::Boolean(_) => JsonKind::Boolean,
            Self::Number => JsonKind::Number,
            Self::Text(_) => JsonKind::Text,
            Self::List(_) => JsonKind::List,
            Self::Object(_) => JsonKind::Object,
        }
    }
}

struct JsonNodeVisitor;

impl<'de> Visitor<'de> for JsonNodeVisitor {
    type Value = JsonNode;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<JsonNode, E> {
        Ok(JsonNode::Null)
    }

    fn visit_none<E>(self) -> Result<JsonNode, E> {
        Ok(JsonNode::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<JsonNode, E> {
        Ok(JsonNode::Boolean(value))
    }

    fn visit_i64<E>(self, _value: i64) -> Result<JsonNode, E> {
        Ok(JsonNode::Number)
    }

    fn visit_u64<E>(self, _value: u64) -> Result<JsonNode, E> {
        Ok(JsonNode::Number)
    }

    fn visit_f64<E>(self, _value: f64) -> Result<JsonNode, E> {
        Ok(JsonNode::Number)
    }

    fn visit_str<E>(self, value: &str) -> Result<JsonNode, E> {
        Ok(JsonNode::Text(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<JsonNode, E> {
        Ok(JsonNode::Text(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<JsonNode, A::Error> {
        let mut list = Vec::new();
        while let Some(item) = items.next_element()? {
            list.push(item);
        }
        Ok(JsonNode::List(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut members: A) -> Result<JsonNode, A::Error> {
        let mut object = Vec::new();
        while let Some(member) = members.next_entry()? {
            object.push(member);
        }
        Ok(JsonNode::Object(object))
    }
}

impl<'de> Deserialize<'de> for JsonNode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonNodeVisitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JsonKind {
    Null,
    Boolean,
    Number,
    Text,
    List,
    Object,
}

/// The JSON a Go struct reads. A `null` gives the zero value of a field, and a `Nullable` field
/// keeps the `null` as a nil pointer or slice.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Shape {
    Text,
    Boolean,
    Object(&'static [(&'static str, Shape)]),
    ListOf(&'static Shape),
    Nullable(&'static Shape),
}

impl Shape {
    fn expected(self) -> JsonKind {
        match self {
            Self::Text => JsonKind::Text,
            Self::Boolean => JsonKind::Boolean,
            Self::Object(_) => JsonKind::Object,
            Self::ListOf(_) => JsonKind::List,
            Self::Nullable(shape) => shape.expected(),
        }
    }

    fn zero(self) -> serde_json::Value {
        match self {
            Self::Text => serde_json::Value::String(String::new()),
            Self::Boolean => serde_json::Value::Bool(false),
            Self::Object(_) => serde_json::Value::Object(serde_json::Map::new()),
            Self::ListOf(_) => serde_json::Value::Array(Vec::new()),
            Self::Nullable(_) => serde_json::Value::Null,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum JsonShapeProblem {
    Syntax(String),
    WrongType {
        path: String,
        found: JsonKind,
        expected: JsonKind,
    },
    UnknownMember {
        path: String,
    },
    RepeatedMember {
        path: String,
    },
}

fn member_path(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

/// Reads `node` as Go's `encoding/json/v2` reads it into a struct with `RejectUnknownMembers`:
/// member names match with case, and a repeated or unknown member is an error.
pub(crate) fn conformed(
    node: JsonNode,
    shape: Shape,
    path: &str,
) -> Result<serde_json::Value, JsonShapeProblem> {
    match (shape, node) {
        (shape, JsonNode::Null) => Ok(shape.zero()),
        (Shape::Nullable(inner), node) => conformed(node, *inner, path),
        (Shape::Text, JsonNode::Text(text)) => Ok(serde_json::Value::String(text)),
        (Shape::Boolean, JsonNode::Boolean(value)) => Ok(serde_json::Value::Bool(value)),
        (Shape::ListOf(item), JsonNode::List(items)) => items
            .into_iter()
            .enumerate()
            .map(|(index, node)| conformed(node, *item, &format!("{path}[{index}]")))
            .collect::<Result<Vec<_>, _>>()
            .map(serde_json::Value::Array),
        (Shape::Object(fields), JsonNode::Object(members)) => {
            let mut object = serde_json::Map::new();
            for (name, node) in members {
                let path = member_path(path, &name);
                if object.contains_key(&name) {
                    return Err(JsonShapeProblem::RepeatedMember { path });
                }
                let Some((_, field)) = fields.iter().find(|(field, _)| *field == name) else {
                    return Err(JsonShapeProblem::UnknownMember { path });
                };
                let value = conformed(node, *field, &path)?;
                object.insert(name, value);
            }
            Ok(serde_json::Value::Object(object))
        }
        (shape, node) => Err(JsonShapeProblem::WrongType {
            path: path.to_owned(),
            found: node.kind(),
            expected: shape.expected(),
        }),
    }
}

pub(crate) fn parsed(text: &str) -> Result<JsonNode, JsonShapeProblem> {
    serde_json::from_str(text).map_err(|error| JsonShapeProblem::Syntax(error.to_string()))
}
