use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;

use indoc::indoc;

use crate::github_template_schema::DefinitionName;
use crate::github_template_schema::DefinitionShape;
use crate::github_template_schema::GithubTemplateSchema;
use crate::github_template_schema::SchemaQueryError;
use crate::source_generators::event_payload_table::formatted_with_rustfmt;

pub const GENERATED_LOOSE_MAPPING_DEFINITIONS: &str = "loose_mapping_definitions.rs";

pub fn generated_loose_mapping_definitions_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../runner/actionlint-workflow-documents/src/lowering")
        .join(GENERATED_LOOSE_MAPPING_DEFINITIONS)
}

#[derive(Debug)]
pub enum LooseMappingDefinitionsError {
    Schema(SchemaQueryError),
    Formatting(String),
}

impl std::fmt::Display for LooseMappingDefinitionsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Schema(error) => write!(formatter, "{error:?}"),
            Self::Formatting(error) => write!(formatter, "rustfmt failed: {error}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LooseMappingValueAcceptance {
    pub accepts_mapping: bool,
    pub accepts_sequence: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LooseMappingDocumentKind {
    Workflow,
    ActionManifest,
}

impl LooseMappingDocumentKind {
    fn variant_name(self) -> &'static str {
        match self {
            Self::Workflow => "Workflow",
            Self::ActionManifest => "ActionManifest",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LooseMappingTableRow {
    pub document_kind: LooseMappingDocumentKind,
    pub schema_definition_name: String,
    pub generated_variant_name: String,
    pub value_acceptance: LooseMappingValueAcceptance,
}

fn loose_mapping_value_acceptance_by_definition_name(
    schema: &GithubTemplateSchema,
) -> Result<BTreeMap<String, LooseMappingValueAcceptance>, SchemaQueryError> {
    let mut values = BTreeMap::new();
    for (name, definition) in &schema.definitions {
        let DefinitionShape::Mapping {
            properties,
            loose_entries: Some(loose),
        } = &definition.shape
        else {
            continue;
        };
        if !properties.is_empty() {
            continue;
        }
        let alternatives = schema.expand_alternatives(&loose.value_definition)?;
        let accepts = |builtin: &str, collection: fn(&DefinitionShape) -> bool| {
            alternatives.iter().any(|alternative: &DefinitionName| {
                ["any", builtin].contains(&alternative.as_str())
                    || schema
                        .resolve_definition(alternative)
                        .is_some_and(|definition| collection(&definition.shape))
            })
        };
        values.insert(
            name.as_str().to_owned(),
            LooseMappingValueAcceptance {
                accepts_mapping: accepts("mapping", |shape| {
                    matches!(shape, DefinitionShape::Mapping { .. })
                }),
                accepts_sequence: accepts("sequence", |shape| {
                    matches!(shape, DefinitionShape::Sequence { .. })
                }),
            },
        );
    }
    Ok(values)
}

fn variant_name(definition: &str) -> String {
    definition
        .split('-')
        .map(|word| {
            let mut characters = word.chars();
            characters
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + characters.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn acceptance(accepted: bool) -> &'static str {
    if accepted { "Accepted" } else { "NotExpected" }
}

pub fn loose_mapping_table_rows(
    workflow: &GithubTemplateSchema,
    action_manifest: &GithubTemplateSchema,
) -> Result<Vec<LooseMappingTableRow>, SchemaQueryError> {
    let mut rows = Vec::new();
    for (document_kind, schema) in [
        (LooseMappingDocumentKind::Workflow, workflow),
        (LooseMappingDocumentKind::ActionManifest, action_manifest),
    ] {
        for (schema_definition_name, value_acceptance) in
            loose_mapping_value_acceptance_by_definition_name(schema)?
        {
            rows.push(LooseMappingTableRow {
                document_kind,
                generated_variant_name: variant_name(&schema_definition_name),
                schema_definition_name,
                value_acceptance,
            });
        }
    }
    Ok(rows)
}

pub fn generate_loose_mapping_definitions(
    workflow: &GithubTemplateSchema,
    action_manifest: &GithubTemplateSchema,
) -> Result<String, LooseMappingDefinitionsError> {
    let rows = loose_mapping_table_rows(workflow, action_manifest)
        .map_err(LooseMappingDefinitionsError::Schema)?;
    formatted_with_rustfmt(&unformatted_loose_mapping_source(&rows))
        .map_err(|error| LooseMappingDefinitionsError::Formatting(error.to_string()))
}

fn unformatted_loose_mapping_source(rows: &[LooseMappingTableRow]) -> String {
    let variants: BTreeSet<(&str, &str)> = rows
        .iter()
        .map(|row| {
            (
                row.schema_definition_name.as_str(),
                row.generated_variant_name.as_str(),
            )
        })
        .collect();
    let mut source = String::from(indoc! {r#"
        // @generated by `mise run record:loose-mappings` from the workflow and manifest schemas.
        use crate::lowering::loose_mappings::InsertedCollectionAcceptance::{Accepted, NotExpected};
        use crate::lowering::loose_mappings::LooseMappingValue;
        use crate::model::DocumentKind;

        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum LooseMappingDefinition {
    "#});
    for (_, variant) in &variants {
        let _ = writeln!(source, "{variant},");
    }
    source.push_str(indoc! {r#"
        }

        impl LooseMappingDefinition {
            pub fn schema_name(self) -> &'static str {
                match self {
    "#});
    for (name, variant) in &variants {
        let _ = writeln!(source, "Self::{variant} => \"{name}\",");
    }
    source.push_str(indoc! {r#"
                }
            }
        }

    "#});
    let _ = writeln!(
        source,
        "pub(crate) static LOOSE_MAPPING_VALUES: [(DocumentKind, LooseMappingDefinition, LooseMappingValue); {}] = [",
        rows.len()
    );
    for row in rows {
        let _ = writeln!(
            source,
            "(DocumentKind::{}, LooseMappingDefinition::{}, LooseMappingValue {{ mapping: {}, sequence: {} }}),",
            row.document_kind.variant_name(),
            row.generated_variant_name,
            acceptance(row.value_acceptance.accepts_mapping),
            acceptance(row.value_acceptance.accepts_sequence),
        );
    }
    source.push_str("];\n");
    source
}
