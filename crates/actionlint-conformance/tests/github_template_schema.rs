use indoc::indoc;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

use actionlint_conformance_testing::AllowedContext;
use actionlint_conformance_testing::ContextName;
use actionlint_conformance_testing::Definition;
use actionlint_conformance_testing::DefinitionName;
use actionlint_conformance_testing::DefinitionShape;
use actionlint_conformance_testing::FunctionName;
use actionlint_conformance_testing::GithubTemplateSchema;
use actionlint_conformance_testing::LooseEntries;
use actionlint_conformance_testing::MaximumArgumentCount;
use actionlint_conformance_testing::PropertyDefinition;
use actionlint_conformance_testing::PropertyListing;
use actionlint_conformance_testing::PropertyName;
use actionlint_conformance_testing::ReachedDefinition;
use actionlint_conformance_testing::SchemaLoadError;
use actionlint_conformance_testing::SchemaLocation;
use actionlint_conformance_testing::SchemaPath;
use actionlint_conformance_testing::SchemaQueryError;
use actionlint_conformance_testing::ShapeKind;

fn definition_name(text: &str) -> DefinitionName {
    DefinitionName::new(text)
}

fn definition_names<const COUNT: usize>(texts: [&str; COUNT]) -> BTreeSet<DefinitionName> {
    texts.into_iter().map(definition_name).collect()
}

fn path(text: &str) -> SchemaPath {
    SchemaPath::parse(text).expect("test path parses")
}

fn schema(json_text: &str) -> GithubTemplateSchema {
    GithubTemplateSchema::from_json_text(json_text).expect("test schema loads")
}

fn named(text: &str) -> AllowedContext {
    AllowedContext::NamedContext {
        name: ContextName::new(text),
    }
}

fn function(name: &str, minimum: u32, maximum: MaximumArgumentCount) -> AllowedContext {
    AllowedContext::Function {
        name: FunctionName::new(name),
        minimum_argument_count: minimum,
        maximum_argument_count: maximum,
    }
}

fn plain_string() -> DefinitionShape {
    DefinitionShape::String {
        constant: None,
        require_non_empty: false,
    }
}

#[test]
fn a_byte_order_mark_before_the_schema_text_is_ignored() {
    let text = indoc! {r#"
        {
          "version": "workflow-v1.0",
          "definitions": {
            "name": {"string": {}}
          }
        }
    "#};
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(&format!("\u{feff}{text}")),
        expected: Ok(GithubTemplateSchema {
            version: Some("workflow-v1.0".to_owned()),
            definitions: BTreeMap::from([(
                definition_name("name"),
                Definition {
                    description: None,
                    allowed_contexts: Vec::new(),
                    shape: plain_string(),
                },
            )]),
        })
    );
}

#[test]
fn each_shape_field_loads_as_its_shape_kind() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "a-mapping": {"mapping": {}},
            "a-sequence": {"sequence": {"item-type": "string"}},
            "a-one-of": {"one-of": ["string", "number"]},
            "a-string": {"string": {}},
            "a-boolean": {"boolean": {}},
            "a-number": {"number": {}},
            "a-null": {"null": {}},
            "allowed": {"allowed-values": ["x", "y"]}
          }
        }
    "#});
    let shape_kinds: BTreeMap<&str, ShapeKind> = schema
        .definitions
        .iter()
        .map(|(name, definition)| (name.as_str(), definition.shape.kind()))
        .collect();
    similar_asserts::assert_eq!(
        actual: shape_kinds,
        expected: BTreeMap::from([
            ("a-boolean", ShapeKind::Boolean),
            ("a-mapping", ShapeKind::Mapping),
            ("a-null", ShapeKind::Null),
            ("a-number", ShapeKind::Number),
            ("a-one-of", ShapeKind::OneOf),
            ("a-sequence", ShapeKind::Sequence),
            ("a-string", ShapeKind::String),
            ("allowed", ShapeKind::AllowedValues),
        ])
    );
}

#[test]
fn a_mapping_lists_its_property_names_value_definitions_and_required_flags() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "root": {
              "mapping": {
                "properties": {
                  "name": "string",
                  "jobs": {"type": "jobs", "required": true, "description": "the jobs"}
                }
              }
            }
          }
        }
    "#});
    similar_asserts::assert_eq!(
        actual: schema.list_mapping_properties(&definition_name("root")),
        expected: Ok(vec![
            PropertyListing {
                property_name: PropertyName::new("jobs"),
                required: true,
                value_definition: definition_name("jobs"),
            },
            PropertyListing {
                property_name: PropertyName::new("name"),
                required: false,
                value_definition: definition_name("string"),
            },
        ])
    );
}

#[test]
fn a_key_reaches_its_property_and_falls_back_to_the_loose_entries_of_the_mapping() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "root": {"mapping": {"properties": {"jobs": "jobs"}}},
            "jobs": {
              "mapping": {
                "properties": {"special": "special-job"},
                "loose-key-type": "string",
                "loose-value-type": "job"
              }
            },
            "job": {"mapping": {"properties": {"steps": "steps"}}},
            "special-job": {"mapping": {"properties": {"steps": "special-steps"}}},
            "steps": {"sequence": {"item-type": "step"}},
            "special-steps": {"sequence": {"item-type": "special-step"}},
            "step": {"mapping": {}},
            "special-step": {"mapping": {}}
          }
        }
    "#});
    let reached = |path_text: &str| {
        (
            path_text.to_owned(),
            schema
                .reachable_definition_names(&definition_name("root"), &path(path_text))
                .expect("path resolves"),
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            reached("jobs.*.steps.*"),
            reached("jobs.build.steps.*"),
            reached("jobs.special.steps.*"),
        ],
        expected: [
            ("jobs.*.steps.*".to_owned(), definition_names(["step"])),
            ("jobs.build.steps.*".to_owned(), definition_names(["step"])),
            ("jobs.special.steps.*".to_owned(), definition_names(["special-step"])),
        ]
    );
}

#[test]
fn a_path_through_a_one_of_reaches_the_definitions_of_every_alternative() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "root": {"mapping": {"properties": {"runs": "runs"}}},
            "runs": {"one-of": ["composite-runs", "node-runs"]},
            "composite-runs": {"mapping": {"properties": {"steps": "steps"}}},
            "node-runs": {"mapping": {"properties": {"main": "string"}}},
            "steps": {"sequence": {"item-type": "steps-item"}},
            "steps-item": {"one-of": ["run-step", "uses-step"]},
            "run-step": {"mapping": {"properties": {"run": "string"}}},
            "uses-step": {"mapping": {"properties": {"uses": "string"}}}
          }
        }
    "#});
    similar_asserts::assert_eq!(
        actual: schema.reachable_definition_names(&definition_name("root"), &path("runs.steps.*")),
        expected: Ok(definition_names(["run-step", "uses-step"]))
    );
}

#[test]
fn one_of_expands_to_leaf_alternatives_transitively_and_stops_at_a_cycle() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "outer": {"one-of": ["inner", "leaf-mapping"]},
            "inner": {"one-of": ["leaf-sequence", "string", "outer"]},
            "leaf-mapping": {"mapping": {}},
            "leaf-sequence": {"sequence": {"item-type": "string"}}
          }
        }
    "#});
    let expanded = |name: &str| {
        (
            name.to_owned(),
            schema.expand_alternatives(&definition_name(name)),
        )
    };
    similar_asserts::assert_eq!(
        actual: [expanded("outer"), expanded("inner"), expanded("leaf-mapping")],
        expected: [
            (
                "outer".to_owned(),
                Ok(definition_names(["leaf-mapping", "leaf-sequence", "string"])),
            ),
            (
                "inner".to_owned(),
                Ok(definition_names(["leaf-mapping", "leaf-sequence", "string"])),
            ),
            ("leaf-mapping".to_owned(), Ok(definition_names(["leaf-mapping"]))),
        ]
    );
}

#[test]
fn queries_report_unknown_and_non_mapping_definitions() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "steps": {"sequence": {"item-type": "string"}}
          }
        }
    "#});
    similar_asserts::assert_eq!(
        actual: schema.list_mapping_properties(&definition_name("no-such-definition")),
        expected: Err(SchemaQueryError::UnknownDefinition {
            definition: definition_name("no-such-definition")
        })
    );
    similar_asserts::assert_eq!(
        actual: schema.list_mapping_properties(&definition_name("steps")),
        expected: Err(SchemaQueryError::NotAMapping {
            definition: definition_name("steps")
        })
    );
    similar_asserts::assert_eq!(
        actual: schema.expand_alternatives(&definition_name("no-such-definition")),
        expected: Err(SchemaQueryError::UnknownDefinition {
            definition: definition_name("no-such-definition")
        })
    );
}

#[test]
fn paths_through_missing_keys_reach_nothing() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "root": {"mapping": {"properties": {"name": "string"}}}
          }
        }
    "#});
    similar_asserts::assert_eq!(
        actual: schema.reachable_definition_names(&definition_name("root"), &path("no-such-key.*")),
        expected: Ok(BTreeSet::new())
    );
}

#[test]
fn nested_definitions_inherit_contexts_of_the_enclosing_definition() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "root": {"mapping": {"properties": {"env": "step-env"}}},
            "step-env": {
              "context": ["env", "hashFiles(1,255)"],
              "mapping": {"loose-key-type": "string", "loose-value-type": "string"}
            }
          }
        }
    "#});
    similar_asserts::assert_eq!(
        actual: schema.reach_definitions(&definition_name("root"), &path("env.*")),
        expected: Ok(BTreeSet::from([ReachedDefinition {
            definition_name: definition_name("string"),
            inherited_allowed_contexts: BTreeSet::from([
                named("env"),
                function("hashFiles", 1, MaximumArgumentCount::Bounded(255)),
            ]),
        }]))
    );
}

#[test]
fn allowed_context_text_parses_into_contexts_and_functions() {
    similar_asserts::assert_eq!(actual: AllowedContext::parse("github"), expected: Some(named("github")));
    similar_asserts::assert_eq!(
        actual: AllowedContext::parse("hashFiles(1,255)"),
        expected: Some(function("hashFiles", 1, MaximumArgumentCount::Bounded(255)))
    );
    similar_asserts::assert_eq!(
        actual: AllowedContext::parse("success(0,MAX)"),
        expected: Some(function("success", 0, MaximumArgumentCount::Unbounded))
    );
    for malformed in [
        "", "f(", "f()", "f(1)", "f(a,2)", "f(3,2)", "(1,2)", "f(1,2)x", "a b",
    ] {
        similar_asserts::assert_eq!(actual: AllowedContext::parse(malformed), expected: None, "{malformed}");
    }
}

#[test]
fn definition_shapes_carry_typed_fields() {
    let schema = schema(indoc! {r#"
        {
          "definitions": {
            "non-empty-string": {"string": {"require-non-empty": true}},
            "jobs": {"mapping": {"loose-key-type": "job-id", "loose-value-type": "job"}},
            "workflow-root-strict": {
              "description": "the root",
              "context": ["github"],
              "mapping": {"properties": {"on": {"type": "on-strict", "required": true}}}
            }
          }
        }
    "#});
    let resolved = |name: &str| schema.resolve_definition(&definition_name(name)).cloned();
    similar_asserts::assert_eq!(
        actual: [
            resolved("non-empty-string"),
            resolved("jobs"),
            resolved("workflow-root-strict"),
        ],
        expected: [
            Some(Definition {
                description: None,
                allowed_contexts: Vec::new(),
                shape: DefinitionShape::String {
                    constant: None,
                    require_non_empty: true,
                },
            }),
            Some(Definition {
                description: None,
                allowed_contexts: Vec::new(),
                shape: DefinitionShape::Mapping {
                    properties: BTreeMap::new(),
                    loose_entries: Some(LooseEntries {
                        key_definition: definition_name("job-id"),
                        value_definition: definition_name("job"),
                    }),
                },
            }),
            Some(Definition {
                description: Some("the root".to_owned()),
                allowed_contexts: vec![named("github")],
                shape: DefinitionShape::Mapping {
                    properties: BTreeMap::from([(
                        PropertyName::new("on"),
                        PropertyDefinition {
                            value_definition: definition_name("on-strict"),
                            required: true,
                            description: None,
                        },
                    )]),
                    loose_entries: None,
                },
            }),
        ]
    );
}

#[test]
fn unknown_definition_field_fails_loading_with_definition_and_field() {
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(indoc! {r#"
            {"definitions": {"workflow-root": {"mapping": {}, "surprise": true}}}
        "#}),
        expected: Err(SchemaLoadError::UnknownField {
            location: SchemaLocation::Definition {
                definition: definition_name("workflow-root")
            },
            field: "surprise".to_owned()
        })
    );
}

#[test]
fn unknown_shape_field_fails_loading_with_definition_shape_and_field() {
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(indoc! {r#"
            {"definitions": {"non-empty-string": {"string": {"is-expression": true}}}}
        "#}),
        expected: Err(SchemaLoadError::UnknownField {
            location: SchemaLocation::Shape {
                definition: definition_name("non-empty-string"),
                shape: ShapeKind::String
            },
            field: "is-expression".to_owned()
        })
    );
}

#[test]
fn unknown_property_field_fails_loading_with_definition_property_and_field() {
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(indoc! {r#"
            {
              "definitions": {
                "workflow-root-strict": {
                  "mapping": {"properties": {"on": {"type": "on-strict", "deprecated": true}}}
                }
              }
            }
        "#}),
        expected: Err(SchemaLoadError::UnknownField {
            location: SchemaLocation::Property {
                definition: definition_name("workflow-root-strict"),
                property: PropertyName::new("on")
            },
            field: "deprecated".to_owned()
        })
    );
}

#[test]
fn unknown_document_field_fails_loading() {
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(r#"{"definitions": {}, "revision": "x"}"#),
        expected: Err(SchemaLoadError::UnknownField {
            location: SchemaLocation::Document,
            field: "revision".to_owned()
        })
    );
}

#[test]
fn definition_with_two_shapes_or_none_fails_loading() {
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(
            r#"{"definitions": {"non-empty-string": {"string": {}, "boolean": {}}}}"#
        ),
        expected: Err(SchemaLoadError::AmbiguousShape {
            definition: definition_name("non-empty-string"),
            shapes: vec![ShapeKind::String, ShapeKind::Boolean]
        })
    );
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(
            r#"{"definitions": {"non-empty-string": {"description": "x"}}}"#
        ),
        expected: Err(SchemaLoadError::MissingShape {
            definition: definition_name("non-empty-string")
        })
    );
}

#[test]
fn malformed_context_and_loose_entries_fail_loading() {
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(
            r#"{"definitions": {"step-if": {"context": ["hashFiles(1,"], "string": {}}}}"#
        ),
        expected: Err(SchemaLoadError::MalformedAllowedContext {
            definition: definition_name("step-if"),
            text: "hashFiles(1,".to_owned()
        })
    );
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(
            r#"{"definitions": {"jobs": {"mapping": {"loose-key-type": "job-id"}}}}"#
        ),
        expected: Err(SchemaLoadError::IncompleteLooseEntries {
            definition: definition_name("jobs")
        })
    );
}

#[test]
fn malformed_json_reports_line_and_column() {
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_json_text(indoc! {r#"
            {
              "definitions": }"#}),
        expected: Err(SchemaLoadError::MalformedJson {
            line: 2,
            column: 18
        })
    );
}

#[test]
fn missing_schema_file_reports_path_and_error_kind() {
    let missing = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("absent-schema.json");
    similar_asserts::assert_eq!(
        actual: GithubTemplateSchema::from_file(&missing),
        expected: Err(SchemaLoadError::UnreadableFile {
            path: missing,
            error_kind: std::io::ErrorKind::NotFound
        })
    );
}
