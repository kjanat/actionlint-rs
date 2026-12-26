use std::io::ErrorKind;
use std::path::PathBuf;

use super::definition::ShapeKind;
use super::names::DefinitionName;
use super::names::PropertyName;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonValueKind {
    Null,
    Boolean,
    Number,
    String,
    Array,
    Object,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaLocation {
    Document,
    Definition {
        definition: DefinitionName,
    },
    Shape {
        definition: DefinitionName,
        shape: ShapeKind,
    },
    Property {
        definition: DefinitionName,
        property: PropertyName,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaLoadError {
    UnreadableFile {
        path: PathBuf,
        error_kind: ErrorKind,
    },
    MalformedJson {
        line: usize,
        column: usize,
    },
    UnexpectedValueKind {
        location: SchemaLocation,
        field: String,
        expected: JsonValueKind,
        found: JsonValueKind,
    },
    UnknownField {
        location: SchemaLocation,
        field: String,
    },
    MissingField {
        location: SchemaLocation,
        field: &'static str,
    },
    MissingShape {
        definition: DefinitionName,
    },
    AmbiguousShape {
        definition: DefinitionName,
        shapes: Vec<ShapeKind>,
    },
    IncompleteLooseEntries {
        definition: DefinitionName,
    },
    MalformedAllowedContext {
        definition: DefinitionName,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaQueryError {
    UnknownDefinition { definition: DefinitionName },
    NotAMapping { definition: DefinitionName },
}
