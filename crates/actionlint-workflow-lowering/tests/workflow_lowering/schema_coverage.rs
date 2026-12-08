use std::collections::{BTreeSet, VecDeque};

use actionlint_conformance_testing::{
    ACTION_MANIFEST_ROOT_DEFINITION_NAME, DefinitionName, DefinitionShape, GithubTemplateSchema,
    WORKFLOW_ROOT_DEFINITION_NAME, WORKFLOW_STRICT_ROOT_DEFINITION_NAME,
};
use actionlint_workflow_lowering::{
    DocumentKind, SCHEMA_DEFINITION_POSITIONS, recognised_keys, required_keys,
};

struct UnhandledProperty {
    document: DocumentKind,
    definition: &'static str,
    property: &'static str,
}

const UNHANDLED_PROPERTIES: &[UnhandledProperty] = &[];

fn reachable_mapping_definitions(
    schema: &GithubTemplateSchema,
    roots: &[&str],
) -> BTreeSet<DefinitionName> {
    let mut pending: VecDeque<DefinitionName> =
        roots.iter().copied().map(DefinitionName::new).collect();
    let mut visited = BTreeSet::new();
    let mut mappings = BTreeSet::new();
    while let Some(name) = pending.pop_front() {
        for reached in schema.expand_alternatives(&name).unwrap() {
            if !visited.insert(reached.clone()) {
                continue;
            }
            let Some(definition) = schema.resolve_definition(&reached) else {
                continue;
            };
            match &definition.shape {
                DefinitionShape::Mapping {
                    properties,
                    loose_entries,
                } => {
                    mappings.insert(reached.clone());
                    pending.extend(
                        properties
                            .values()
                            .map(|property| property.value_definition.clone()),
                    );
                    pending.extend(
                        loose_entries
                            .iter()
                            .map(|loose| loose.value_definition.clone()),
                    );
                }
                DefinitionShape::Sequence { item_definition } => {
                    pending.push_back(item_definition.clone());
                }
                _ => {}
            }
        }
    }
    mappings
}

fn check_document(
    schema: &GithubTemplateSchema,
    document: DocumentKind,
    roots: &[&str],
    failures: &mut Vec<String>,
) -> usize {
    let mut unhandled_count = 0;
    for definition_name in reachable_mapping_definitions(schema, roots) {
        let properties = schema.list_mapping_properties(&definition_name).unwrap();
        let positions: Vec<_> = SCHEMA_DEFINITION_POSITIONS
            .iter()
            .filter(|entry| {
                entry.document == document && entry.definition == definition_name.as_str()
            })
            .map(|entry| entry.position)
            .collect();
        for property in &properties {
            let name = property.property_name.as_str();
            let handled = !positions.is_empty()
                && positions
                    .iter()
                    .all(|position| recognised_keys(*position).contains(&name));
            let listed = UNHANDLED_PROPERTIES.iter().any(|entry| {
                entry.document == document
                    && entry.definition == definition_name.as_str()
                    && entry.property == name
            });
            match (handled, listed) {
                (true, true) => failures.push(format!(
                    "{document:?} {} {name} is handled but listed as unhandled",
                    definition_name.as_str()
                )),
                (false, false) => failures.push(format!(
                    "{document:?} {} {name} is unhandled and missing from the list",
                    definition_name.as_str()
                )),
                (false, true) => unhandled_count += 1,
                (true, false) => {}
            }
            if property.required
                && positions
                    .iter()
                    .any(|position| !required_keys(*position).contains(&name))
            {
                failures.push(format!(
                    "{document:?} {} requires {name} and lowering does not",
                    definition_name.as_str()
                ));
            }
        }
    }
    unhandled_count
}

#[test]
fn lowering_recognises_every_property_of_githubs_schemas() {
    let workflow_schema = GithubTemplateSchema::workflow().unwrap();
    let action_schema = GithubTemplateSchema::action_manifest().unwrap();
    let mut failures = Vec::new();
    let unhandled = check_document(
        &workflow_schema,
        DocumentKind::Workflow,
        &[
            WORKFLOW_ROOT_DEFINITION_NAME,
            WORKFLOW_STRICT_ROOT_DEFINITION_NAME,
        ],
        &mut failures,
    ) + check_document(
        &action_schema,
        DocumentKind::ActionManifest,
        &[ACTION_MANIFEST_ROOT_DEFINITION_NAME],
        &mut failures,
    );
    assert_eq!(unhandled, UNHANDLED_PROPERTIES.len());
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn every_schema_definition_position_names_a_mapping_of_its_schema() {
    let workflow_schema = GithubTemplateSchema::workflow().unwrap();
    let action_schema = GithubTemplateSchema::action_manifest().unwrap();
    for entry in SCHEMA_DEFINITION_POSITIONS {
        let schema = match entry.document {
            DocumentKind::Workflow => &workflow_schema,
            DocumentKind::ActionManifest => &action_schema,
        };
        let definition = schema
            .resolve_definition(&DefinitionName::new(entry.definition))
            .unwrap_or_else(|| panic!("{} is not defined", entry.definition));
        assert!(
            matches!(definition.shape, DefinitionShape::Mapping { .. }),
            "{}",
            entry.definition
        );
    }
}
