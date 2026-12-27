use std::collections::BTreeMap;

use super::allowed_context::AllowedContext;
use super::names::DefinitionName;
use super::names::PropertyName;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubTemplateSchema {
    pub version: Option<String>,
    pub definitions: BTreeMap<DefinitionName, Definition>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub description: Option<String>,
    pub allowed_contexts: Vec<AllowedContext>,
    pub shape: DefinitionShape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyDefinition {
    pub value_definition: DefinitionName,
    pub required: bool,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LooseEntries {
    pub key_definition: DefinitionName,
    pub value_definition: DefinitionName,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefinitionShape {
    Mapping {
        properties: BTreeMap<PropertyName, PropertyDefinition>,
        loose_entries: Option<LooseEntries>,
    },
    Sequence {
        item_definition: DefinitionName,
    },
    OneOf {
        alternatives: Vec<DefinitionName>,
    },
    String {
        constant: Option<String>,
        require_non_empty: bool,
    },
    Boolean,
    Number,
    Null,
    AllowedValues {
        values: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShapeKind {
    Mapping,
    Sequence,
    OneOf,
    String,
    Boolean,
    Number,
    Null,
    AllowedValues,
}

impl DefinitionShape {
    pub fn kind(&self) -> ShapeKind {
        match self {
            Self::Mapping { .. } => ShapeKind::Mapping,
            Self::Sequence { .. } => ShapeKind::Sequence,
            Self::OneOf { .. } => ShapeKind::OneOf,
            Self::String { .. } => ShapeKind::String,
            Self::Boolean => ShapeKind::Boolean,
            Self::Number => ShapeKind::Number,
            Self::Null => ShapeKind::Null,
            Self::AllowedValues { .. } => ShapeKind::AllowedValues,
        }
    }
}
