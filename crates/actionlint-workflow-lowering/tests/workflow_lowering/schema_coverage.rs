use std::collections::{BTreeSet, HashMap, VecDeque};

use actionlint_conformance_testing::{
    ACTION_MANIFEST_ROOT_DEFINITION_NAME, DefinitionName, DefinitionShape, GithubTemplateSchema,
    WORKFLOW_ROOT_DEFINITION_NAME, WORKFLOW_STRICT_ROOT_DEFINITION_NAME, upstream_checkouts,
};
use actionlint_workflow_lowering::{
    DocumentKind, SCHEMA_DEFINITION_POSITIONS, recognised_keys, required_keys,
};
use actionlint_workflow_model::MappingPosition;

struct UnhandledProperty {
    document: DocumentKind,
    definition: &'static str,
    property: &'static str,
}

const UNHANDLED_PROPERTIES: &[UnhandledProperty] = &[];

struct KeyFromAnotherSource {
    position: MappingPosition,
    key: &'static str,
    source: &'static str,
}

const SCHEMASTORE_WORKFLOW_CACHE_MODE: &str =
    "upstream/schemastore/src/schemas/json/github-workflow.json#/definitions/cacheMode";
const SCHEMASTORE_ACTION_ROOT: &str =
    "upstream/schemastore/src/schemas/json/github-action.json#/properties";
const SCHEMASTORE_ACTION_INPUT: &str =
    "upstream/schemastore/src/schemas/json/github-action.json#/properties/inputs/patternProperties";

const KEYS_FROM_OTHER_SOURCES: &[KeyFromAnotherSource] = &[
    KeyFromAnotherSource {
        position: MappingPosition::WorkflowRoot,
        key: "cache-mode",
        source: SCHEMASTORE_WORKFLOW_CACHE_MODE,
    },
    KeyFromAnotherSource {
        position: MappingPosition::StepRunningJob,
        key: "cache-mode",
        source: SCHEMASTORE_WORKFLOW_CACHE_MODE,
    },
    KeyFromAnotherSource {
        position: MappingPosition::ReusableWorkflowCallJob,
        key: "cache-mode",
        source: SCHEMASTORE_WORKFLOW_CACHE_MODE,
    },
    KeyFromAnotherSource {
        position: MappingPosition::ActionManifestRoot,
        key: "author",
        source: SCHEMASTORE_ACTION_ROOT,
    },
    KeyFromAnotherSource {
        position: MappingPosition::ActionManifestRoot,
        key: "branding",
        source: SCHEMASTORE_ACTION_ROOT,
    },
    KeyFromAnotherSource {
        position: MappingPosition::ActionInput,
        key: "description",
        source: SCHEMASTORE_ACTION_INPUT,
    },
    KeyFromAnotherSource {
        position: MappingPosition::ActionInput,
        key: "required",
        source: SCHEMASTORE_ACTION_INPUT,
    },
    KeyFromAnotherSource {
        position: MappingPosition::ActionInput,
        key: "deprecationMessage",
        source: SCHEMASTORE_ACTION_INPUT,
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

fn source_names_key(entry: &KeyFromAnotherSource) -> bool {
    let Some((relative_path, pointer)) = entry
        .source
        .strip_prefix("upstream/")
        .and_then(|source| source.split_once('#'))
    else {
        return false;
    };
    let path = upstream_checkouts::upstream_directory().join(relative_path);
    let schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let Some(target) = schema.pointer(pointer) else {
        return false;
    };
    let mentions_key = |value: &serde_json::Value| {
        value
            .get("properties")
            .and_then(|properties| properties.get(entry.key))
            .is_some()
    };
    match target {
        serde_json::Value::Object(object) if pointer.ends_with("/patternProperties") => {
            object.values().any(mentions_key)
        }
        serde_json::Value::Object(object) if pointer.ends_with("/properties") => {
            object.contains_key(entry.key)
        }
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_)
        | serde_json::Value::Array(_)
        | serde_json::Value::Object(_) => {
            target.get("enum").is_some() && schema_references(&schema, pointer, entry.key)
        }
    }
}

fn schema_references(schema: &serde_json::Value, pointer: &str, key: &str) -> bool {
    let reference = format!("#{pointer}");
    let mut pending = vec![schema];
    while let Some(value) = pending.pop() {
        match value {
            serde_json::Value::Object(object) => {
                if object
                    .get(key)
                    .and_then(|property| property.get("$ref"))
                    .and_then(serde_json::Value::as_str)
                    == Some(reference.as_str())
                {
                    return true;
                }
                pending.extend(object.values());
            }
            serde_json::Value::Array(items) => pending.extend(items),
            serde_json::Value::Null
            | serde_json::Value::Bool(_)
            | serde_json::Value::Number(_)
            | serde_json::Value::String(_) => {}
        }
    }
    false
}

#[test]
#[ignore = "mise run test:compatibility checks this against the pinned upstream checkouts"]
fn every_recognised_key_is_a_schema_property_or_has_another_source() {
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
            let listed = KEYS_FROM_OTHER_SOURCES
                .iter()
                .any(|entry| entry.position == *position && entry.key == *key);
            match (in_schema, listed) {
                (true, true) => failures.push(format!(
                    "{position:?} {key} is a schema property and listed as another source's key"
                )),
                (false, false) => failures.push(format!(
                    "{position:?} {key} is missing from the schema and from the list"
                )),
                (true, false) | (false, true) => {}
            }
        }
    }
    for entry in KEYS_FROM_OTHER_SOURCES {
        if !recognised_keys(entry.position).contains(&entry.key) {
            failures.push(format!(
                "{:?} {} is listed and not recognised",
                entry.position, entry.key
            ));
        }
        if !source_names_key(entry) {
            failures.push(format!(
                "{} does not name {:?} {}",
                entry.source, entry.position, entry.key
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
