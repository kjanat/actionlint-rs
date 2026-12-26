mod schema_positions;

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::VecDeque;

use actionlint_conformance_testing::ACTION_MANIFEST_ROOT_DEFINITION_NAME;
use actionlint_conformance_testing::DefinitionName;
use actionlint_conformance_testing::DefinitionShape;
use actionlint_conformance_testing::GithubTemplateSchema;
use actionlint_conformance_testing::WORKFLOW_ROOT_DEFINITION_NAME;
use actionlint_conformance_testing::WORKFLOW_STRICT_ROOT_DEFINITION_NAME;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::MappingPosition;
use actionlint_workflow_documents::model::recognised_keys;
use actionlint_workflow_documents::model::required_keys;

use crate::schema_positions::SCHEMA_DEFINITION_POSITIONS;

struct UnhandledProperty {
    document: DocumentKind,
    definition: &'static str,
    property: &'static str,
}

const UNHANDLED_PROPERTIES: &[UnhandledProperty] = &[];

struct KeyOutsideTheSchemas {
    position: MappingPosition,
    key: &'static str,
}

const KEYS_OUTSIDE_THE_SCHEMAS: &[KeyOutsideTheSchemas] = &[
    KeyOutsideTheSchemas {
        position: MappingPosition::WorkflowRoot,
        key: "cache-mode",
    },
    KeyOutsideTheSchemas {
        position: MappingPosition::StepRunningJob,
        key: "cache-mode",
    },
    KeyOutsideTheSchemas {
        position: MappingPosition::ReusableWorkflowCallJob,
        key: "cache-mode",
    },
    KeyOutsideTheSchemas {
        position: MappingPosition::ActionManifestRoot,
        key: "author",
    },
    KeyOutsideTheSchemas {
        position: MappingPosition::ActionManifestRoot,
        key: "branding",
    },
    KeyOutsideTheSchemas {
        position: MappingPosition::ActionInput,
        key: "description",
    },
    KeyOutsideTheSchemas {
        position: MappingPosition::ActionInput,
        key: "required",
    },
    KeyOutsideTheSchemas {
        position: MappingPosition::ActionInput,
        key: "deprecationMessage",
    },
];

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
                DefinitionShape::OneOf { .. }
                | DefinitionShape::String { .. }
                | DefinitionShape::Boolean
                | DefinitionShape::Number
                | DefinitionShape::Null
                | DefinitionShape::AllowedValues { .. } => {}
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
#[ignore = "mise run test:compatibility checks this against the pinned upstream checkouts"]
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
    similar_asserts::assert_eq!(actual: unhandled, expected: UNHANDLED_PROPERTIES.len());
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "mise run test:compatibility checks this against the pinned upstream checkouts"]
fn every_recognised_key_is_a_schema_property_or_is_listed() {
    let workflow_schema = GithubTemplateSchema::workflow().unwrap();
    let action_schema = GithubTemplateSchema::action_manifest().unwrap();
    let mut schema_keys: HashMap<MappingPosition, BTreeSet<String>> = HashMap::new();
    for entry in SCHEMA_DEFINITION_POSITIONS {
        let schema = match entry.document {
            DocumentKind::Workflow => &workflow_schema,
            DocumentKind::ActionManifest => &action_schema,
        };
        let properties = schema
            .list_mapping_properties(&DefinitionName::new(entry.definition))
            .unwrap();
        schema_keys.entry(entry.position).or_default().extend(
            properties
                .iter()
                .map(|property| property.property_name.as_str().to_owned()),
        );
    }
    let mut failures = Vec::new();
    for (position, keys) in &schema_keys {
        for key in recognised_keys(*position) {
            let in_schema = keys.contains(*key);
            let listed = KEYS_OUTSIDE_THE_SCHEMAS
                .iter()
                .any(|entry| entry.position == *position && entry.key == *key);
            match (in_schema, listed) {
                (true, true) => failures.push(format!(
                    "{position:?} {key} is a schema property and listed as outside the schemas"
                )),
                (false, false) => failures.push(format!(
                    "{position:?} {key} is missing from the schema and from the list"
                )),
                (true, false) | (false, true) => {}
            }
        }
    }
    for entry in KEYS_OUTSIDE_THE_SCHEMAS {
        if !recognised_keys(entry.position).contains(&entry.key) {
            failures.push(format!(
                "{:?} {} is listed and not recognised",
                entry.position, entry.key
            ));
        }
    }
    failures.sort();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "mise run test:compatibility checks this against the pinned upstream checkouts"]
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
