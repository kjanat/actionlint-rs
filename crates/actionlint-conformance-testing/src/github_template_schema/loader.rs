use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Map;
use serde_json::Value;

use crate::upstream_checkouts;

use super::allowed_context::AllowedContext;
use super::definition::Definition;
use super::definition::DefinitionShape;
use super::definition::GithubTemplateSchema;
use super::definition::LooseEntries;
use super::definition::PropertyDefinition;
use super::definition::ShapeKind;
use super::errors::JsonValueKind;
use super::errors::SchemaLoadError;
use super::errors::SchemaLocation;
use super::names::DefinitionName;
use super::names::PropertyName;

const WORKFLOW_SCHEMA_RELATIVE_PATH: &str = "workflow-parser/src/workflow-v1.0.json";
const ACTION_MANIFEST_SCHEMA_RELATIVE_PATH: &str = "src/Runner.Worker/action_yaml.json";

const BYTE_ORDER_MARK: char = '\u{feff}';
const DOCUMENT_FIELDS: [&str; 2] = ["definitions", "version"];
const DESCRIPTION_FIELD: &str = "description";
const CONTEXT_FIELD: &str = "context";
const SHAPE_FIELDS: [(&str, ShapeKind); 8] = [
    ("mapping", ShapeKind::Mapping),
    ("sequence", ShapeKind::Sequence),
    ("one-of", ShapeKind::OneOf),
    ("string", ShapeKind::String),
    ("boolean", ShapeKind::Boolean),
    ("number", ShapeKind::Number),
    ("null", ShapeKind::Null),
    ("allowed-values", ShapeKind::AllowedValues),
];
const MAPPING_FIELDS: [&str; 3] = ["properties", "loose-key-type", "loose-value-type"];
const PROPERTY_FIELDS: [&str; 3] = ["type", "required", "description"];
const SEQUENCE_FIELDS: [&str; 1] = ["item-type"];
const STRING_FIELDS: [&str; 2] = ["constant", "require-non-empty"];
const NO_FIELDS: [&str; 0] = [];

fn kind_of(value: &Value) -> JsonValueKind {
    match value {
        Value::Null => JsonValueKind::Null,
        Value::Bool(_) => JsonValueKind::Boolean,
        Value::Number(_) => JsonValueKind::Number,
        Value::String(_) => JsonValueKind::String,
        Value::Array(_) => JsonValueKind::Array,
        Value::Object(_) => JsonValueKind::Object,
    }
}

fn mismatch(
    location: &SchemaLocation,
    field: &str,
    expected: JsonValueKind,
    found: &Value,
) -> SchemaLoadError {
    SchemaLoadError::UnexpectedValueKind {
        location: location.clone(),
        field: field.to_owned(),
        expected,
        found: kind_of(found),
    }
}

fn read_string(
    value: &Value,
    location: &SchemaLocation,
    field: &str,
) -> Result<String, SchemaLoadError> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| mismatch(location, field, JsonValueKind::String, value))
}

fn read_string_array(
    value: &Value,
    location: &SchemaLocation,
    field: &str,
) -> Result<Vec<String>, SchemaLoadError> {
    let elements = value
        .as_array()
        .ok_or_else(|| mismatch(location, field, JsonValueKind::Array, value))?;
    elements
        .iter()
        .map(|element| read_string(element, location, field))
        .collect()
}

struct ObjectReader<'document> {
    location: SchemaLocation,
    fields: &'document Map<String, Value>,
}

impl<'document> ObjectReader<'document> {
    fn new(
        value: &'document Value,
        location: SchemaLocation,
        field: &str,
    ) -> Result<Self, SchemaLoadError> {
        let fields = value
            .as_object()
            .ok_or_else(|| mismatch(&location, field, JsonValueKind::Object, value))?;
        Ok(Self { location, fields })
    }

    fn reject_unknown_fields(&self, allowed: &[&str]) -> Result<(), SchemaLoadError> {
        match self
            .fields
            .keys()
            .find(|field| !allowed.contains(&field.as_str()))
        {
            Some(field) => Err(SchemaLoadError::UnknownField {
                location: self.location.clone(),
                field: field.clone(),
            }),
            None => Ok(()),
        }
    }

    fn required(&self, field: &'static str) -> Result<&'document Value, SchemaLoadError> {
        self.fields
            .get(field)
            .ok_or_else(|| SchemaLoadError::MissingField {
                location: self.location.clone(),
                field,
            })
    }

    fn optional_string(&self, field: &str) -> Result<Option<String>, SchemaLoadError> {
        self.fields
            .get(field)
            .map(|value| read_string(value, &self.location, field))
            .transpose()
    }

    fn required_string(&self, field: &'static str) -> Result<String, SchemaLoadError> {
        read_string(self.required(field)?, &self.location, field)
    }

    fn optional_boolean(&self, field: &str) -> Result<Option<bool>, SchemaLoadError> {
        self.fields
            .get(field)
            .map(|value| {
                value
                    .as_bool()
                    .ok_or_else(|| mismatch(&self.location, field, JsonValueKind::Boolean, value))
            })
            .transpose()
    }
}

fn parse_property(
    definition: &DefinitionName,
    property: &PropertyName,
    value: &Value,
) -> Result<PropertyDefinition, SchemaLoadError> {
    let location = SchemaLocation::Property {
        definition: definition.clone(),
        property: property.clone(),
    };
    if let Value::String(value_definition) = value {
        return Ok(PropertyDefinition {
            value_definition: DefinitionName::new(value_definition.as_str()),
            required: false,
            description: None,
        });
    }
    let reader = ObjectReader::new(value, location, property.as_str())?;
    reader.reject_unknown_fields(&PROPERTY_FIELDS)?;
    Ok(PropertyDefinition {
        value_definition: DefinitionName::new(reader.required_string("type")?),
        required: reader.optional_boolean("required")?.unwrap_or(false),
        description: reader.optional_string(DESCRIPTION_FIELD)?,
    })
}

fn parse_mapping(
    definition: &DefinitionName,
    value: &Value,
) -> Result<DefinitionShape, SchemaLoadError> {
    let location = SchemaLocation::Shape {
        definition: definition.clone(),
        shape: ShapeKind::Mapping,
    };
    let reader = ObjectReader::new(value, location.clone(), "mapping")?;
    reader.reject_unknown_fields(&MAPPING_FIELDS)?;
    let mut properties = BTreeMap::new();
    if let Some(properties_value) = reader.fields.get("properties") {
        let properties_reader = ObjectReader::new(properties_value, location, "properties")?;
        for (key, property_value) in properties_reader.fields {
            let property_name = PropertyName::new(key.as_str());
            let property = parse_property(definition, &property_name, property_value)?;
            properties.insert(property_name, property);
        }
    }
    let loose_entries = match (
        reader.optional_string("loose-key-type")?,
        reader.optional_string("loose-value-type")?,
    ) {
        (Some(key), Some(value)) => Some(LooseEntries {
            key_definition: DefinitionName::new(key),
            value_definition: DefinitionName::new(value),
        }),
        (None, None) => None,
        _ => {
            return Err(SchemaLoadError::IncompleteLooseEntries {
                definition: definition.clone(),
            });
        }
    };
    Ok(DefinitionShape::Mapping {
        properties,
        loose_entries,
    })
}

fn parse_sequence(
    definition: &DefinitionName,
    value: &Value,
) -> Result<DefinitionShape, SchemaLoadError> {
    let location = SchemaLocation::Shape {
        definition: definition.clone(),
        shape: ShapeKind::Sequence,
    };
    let reader = ObjectReader::new(value, location, "sequence")?;
    reader.reject_unknown_fields(&SEQUENCE_FIELDS)?;
    Ok(DefinitionShape::Sequence {
        item_definition: DefinitionName::new(reader.required_string("item-type")?),
    })
}

fn parse_string(
    definition: &DefinitionName,
    value: &Value,
) -> Result<DefinitionShape, SchemaLoadError> {
    let location = SchemaLocation::Shape {
        definition: definition.clone(),
        shape: ShapeKind::String,
    };
    let reader = ObjectReader::new(value, location, "string")?;
    reader.reject_unknown_fields(&STRING_FIELDS)?;
    Ok(DefinitionShape::String {
        constant: reader.optional_string("constant")?,
        require_non_empty: reader
            .optional_boolean("require-non-empty")?
            .unwrap_or(false),
    })
}

fn parse_empty_shape(
    definition: &DefinitionName,
    kind: ShapeKind,
    field: &str,
    value: &Value,
    shape: DefinitionShape,
) -> Result<DefinitionShape, SchemaLoadError> {
    let location = SchemaLocation::Shape {
        definition: definition.clone(),
        shape: kind,
    };
    ObjectReader::new(value, location, field)?.reject_unknown_fields(&NO_FIELDS)?;
    Ok(shape)
}

fn parse_shape(
    definition: &DefinitionName,
    kind: ShapeKind,
    field: &str,
    value: &Value,
) -> Result<DefinitionShape, SchemaLoadError> {
    let location = SchemaLocation::Shape {
        definition: definition.clone(),
        shape: kind,
    };
    match kind {
        ShapeKind::Mapping => parse_mapping(definition, value),
        ShapeKind::Sequence => parse_sequence(definition, value),
        ShapeKind::String => parse_string(definition, value),
        ShapeKind::OneOf => Ok(DefinitionShape::OneOf {
            alternatives: read_string_array(value, &location, field)?
                .into_iter()
                .map(DefinitionName::new)
                .collect(),
        }),
        ShapeKind::AllowedValues => Ok(DefinitionShape::AllowedValues {
            values: read_string_array(value, &location, field)?,
        }),
        ShapeKind::Boolean => {
            parse_empty_shape(definition, kind, field, value, DefinitionShape::Boolean)
        }
        ShapeKind::Number => {
            parse_empty_shape(definition, kind, field, value, DefinitionShape::Number)
        }
        ShapeKind::Null => parse_empty_shape(definition, kind, field, value, DefinitionShape::Null),
    }
}

fn parse_allowed_contexts(
    definition: &DefinitionName,
    reader: &ObjectReader<'_>,
) -> Result<Vec<AllowedContext>, SchemaLoadError> {
    let Some(context_value) = reader.fields.get(CONTEXT_FIELD) else {
        return Ok(Vec::new());
    };
    read_string_array(context_value, &reader.location, CONTEXT_FIELD)?
        .into_iter()
        .map(|text| {
            AllowedContext::parse(&text).ok_or_else(|| SchemaLoadError::MalformedAllowedContext {
                definition: definition.clone(),
                text,
            })
        })
        .collect()
}

fn parse_definition(
    definition: &DefinitionName,
    value: &Value,
) -> Result<Definition, SchemaLoadError> {
    let location = SchemaLocation::Definition {
        definition: definition.clone(),
    };
    let reader = ObjectReader::new(value, location, definition.as_str())?;
    let mut allowed_fields = vec![DESCRIPTION_FIELD, CONTEXT_FIELD];
    allowed_fields.extend(SHAPE_FIELDS.iter().map(|(field, _)| *field));
    reader.reject_unknown_fields(&allowed_fields)?;
    let present_shapes: Vec<(&str, ShapeKind)> = SHAPE_FIELDS
        .iter()
        .filter(|(field, _)| reader.fields.contains_key(*field))
        .copied()
        .collect();
    let (field, kind) = match present_shapes.as_slice() {
        [] => {
            return Err(SchemaLoadError::MissingShape {
                definition: definition.clone(),
            });
        }
        [only] => *only,
        several => {
            return Err(SchemaLoadError::AmbiguousShape {
                definition: definition.clone(),
                shapes: several.iter().map(|(_, kind)| *kind).collect(),
            });
        }
    };
    let shape_value = reader.required(field)?;
    Ok(Definition {
        description: reader.optional_string(DESCRIPTION_FIELD)?,
        allowed_contexts: parse_allowed_contexts(definition, &reader)?,
        shape: parse_shape(definition, kind, field, shape_value)?,
    })
}

impl GithubTemplateSchema {
    pub fn from_json_text(json_text: &str) -> Result<Self, SchemaLoadError> {
        let document: Value =
            serde_json::from_str(json_text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(json_text))
                .map_err(|error| SchemaLoadError::MalformedJson {
                    line: error.line(),
                    column: error.column(),
                })?;
        let reader = ObjectReader::new(&document, SchemaLocation::Document, "")?;
        reader.reject_unknown_fields(&DOCUMENT_FIELDS)?;
        let definitions_value = reader.required("definitions")?;
        let definitions_reader =
            ObjectReader::new(definitions_value, SchemaLocation::Document, "definitions")?;
        let mut definitions = BTreeMap::new();
        for (key, definition_value) in definitions_reader.fields {
            let name = DefinitionName::new(key.as_str());
            let definition = parse_definition(&name, definition_value)?;
            definitions.insert(name, definition);
        }
        Ok(Self {
            version: reader.optional_string("version")?,
            definitions,
        })
    }

    pub fn from_file(path: &Path) -> Result<Self, SchemaLoadError> {
        let json_text =
            fs::read_to_string(path).map_err(|error| SchemaLoadError::UnreadableFile {
                path: path.to_path_buf(),
                error_kind: error.kind(),
            })?;
        Self::from_json_text(&json_text)
    }

    pub fn workflow() -> Result<Self, SchemaLoadError> {
        Self::from_file(
            &upstream_checkouts::actions_languageservices().join(WORKFLOW_SCHEMA_RELATIVE_PATH),
        )
    }

    pub fn action_manifest() -> Result<Self, SchemaLoadError> {
        Self::from_file(
            &upstream_checkouts::actions_runner().join(ACTION_MANIFEST_SCHEMA_RELATIVE_PATH),
        )
    }
}
