use indoc::indoc;
use std::collections::{BTreeMap, BTreeSet};

use actionlint_conformance_testing::{
    ACTION_MANIFEST_ROOT_DEFINITION_NAME, AllowedContext, ContextName, DefinitionName,
    DefinitionShape, FunctionName, GithubTemplateSchema, MaximumArgumentCount, PropertyName,
    SchemaLoadError, SchemaLocation, SchemaPath, SchemaQueryError, ShapeKind,
    WORKFLOW_ROOT_DEFINITION_NAME, WORKFLOW_STRICT_ROOT_DEFINITION_NAME, upstream_checkouts,
};

fn workflow_schema_path() -> std::path::PathBuf {
    upstream_checkouts::actions_languageservices().join("workflow-parser/src/workflow-v1.0.json")
}

fn action_manifest_schema_path() -> std::path::PathBuf {
    upstream_checkouts::actions_runner().join("src/Runner.Worker/action_yaml.json")
}

fn workflow_schema_source() -> String {
    std::fs::read_to_string(workflow_schema_path()).expect("workflow schema file is present")
}

fn action_manifest_schema_source() -> String {
    std::fs::read_to_string(action_manifest_schema_path())
        .expect("action manifest schema file is present")
}

fn definition_name(text: &str) -> DefinitionName {
    DefinitionName::new(text)
}

fn path(text: &str) -> SchemaPath {
    SchemaPath::parse(text).expect("test path parses")
}

fn workflow_schema() -> GithubTemplateSchema {
    GithubTemplateSchema::workflow().expect("workflow schema loads")
}

fn action_manifest_schema() -> GithubTemplateSchema {
    GithubTemplateSchema::action_manifest().expect("action manifest schema loads")
}

fn shape_counts(schema: &GithubTemplateSchema) -> BTreeMap<ShapeKind, usize> {
    let mut counts = BTreeMap::new();
    for definition in schema.definitions.values() {
        *counts.entry(definition.shape.kind()).or_insert(0) += 1;
    }
    counts
}

fn mapping_property_names(schema: &GithubTemplateSchema, name: &str) -> BTreeSet<String> {
    schema
        .list_mapping_properties(&definition_name(name))
        .expect("definition is a mapping")
        .into_iter()
        .map(|listing| listing.property_name.as_str().to_owned())
        .collect()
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

fn sole_reached_contexts(
    schema: &GithubTemplateSchema,
    root: &str,
    path_text: &str,
    expected_definition: &str,
) -> BTreeSet<AllowedContext> {
    let reached = schema
        .reach_definitions(&definition_name(root), &path(path_text))
        .expect("path resolves");
    assert_eq!(reached.len(), 1, "{reached:?}");
    let only = reached.into_iter().next().expect("one reached definition");
    assert_eq!(only.definition_name, definition_name(expected_definition));
    only.inherited_allowed_contexts
}

fn mutated_workflow_text(mutate: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut document: serde_json::Value =
        serde_json::from_str(&workflow_schema_source()).expect("embedded schema is JSON");
    mutate(&mut document);
    serde_json::to_string(&document).expect("document serializes")
}

#[test]
fn both_schemas_load_from_their_embedded_sources() {
    assert_eq!(workflow_schema().version.as_deref(), Some("workflow-v1.0"));
    assert_eq!(action_manifest_schema().version, None);
    assert_eq!(
        GithubTemplateSchema::from_json_text(&workflow_schema_source()),
        Ok(workflow_schema())
    );
    assert_eq!(
        GithubTemplateSchema::from_json_text(&action_manifest_schema_source()),
        Ok(action_manifest_schema())
    );
}

#[test]
fn workflow_schema_has_pinned_definition_counts_per_shape() {
    let schema = workflow_schema();
    assert_eq!(schema.definitions.len(), 304);
    assert_eq!(
        shape_counts(&schema),
        BTreeMap::from([
            (ShapeKind::Mapping, 72),
            (ShapeKind::Sequence, 29),
            (ShapeKind::OneOf, 88),
            (ShapeKind::String, 74),
            (ShapeKind::Boolean, 5),
            (ShapeKind::Number, 4),
            (ShapeKind::Null, 9),
            (ShapeKind::AllowedValues, 23),
        ])
    );
}

#[test]
fn action_manifest_schema_has_pinned_definition_counts_per_shape() {
    let schema = action_manifest_schema();
    assert_eq!(schema.definitions.len(), 25);
    assert_eq!(
        shape_counts(&schema),
        BTreeMap::from([
            (ShapeKind::Mapping, 14),
            (ShapeKind::Sequence, 2),
            (ShapeKind::OneOf, 2),
            (ShapeKind::String, 6),
            (ShapeKind::Boolean, 1),
        ])
    );
}

#[test]
fn workflow_root_lists_its_property_names_with_required_flags() {
    let schema = workflow_schema();
    assert_eq!(
        mapping_property_names(&schema, WORKFLOW_ROOT_DEFINITION_NAME),
        BTreeSet::from(
            [
                "concurrency",
                "defaults",
                "description",
                "env",
                "jobs",
                "name",
                "on",
                "permissions",
                "run-name",
            ]
            .map(str::to_owned)
        )
    );
    let required: Vec<String> = schema
        .list_mapping_properties(&definition_name(WORKFLOW_ROOT_DEFINITION_NAME))
        .expect("mapping")
        .into_iter()
        .filter(|listing| listing.required)
        .map(|listing| listing.property_name.as_str().to_owned())
        .collect();
    assert_eq!(required, ["jobs"]);
    let strict_required: Vec<String> = schema
        .list_mapping_properties(&definition_name(WORKFLOW_STRICT_ROOT_DEFINITION_NAME))
        .expect("mapping")
        .into_iter()
        .filter(|listing| listing.required)
        .map(|listing| listing.property_name.as_str().to_owned())
        .collect();
    assert_eq!(strict_required, ["jobs", "on"]);
}

#[test]
fn workflow_steps_reach_step_definitions_with_the_step_properties() {
    let schema = workflow_schema();
    let reached = schema
        .reachable_definition_names(
            &definition_name(WORKFLOW_ROOT_DEFINITION_NAME),
            &path("jobs.*.steps.*"),
        )
        .expect("path resolves");
    let run_step = definition_name("run-step");
    let regular_step = definition_name("regular-step");
    assert!(reached.contains(&run_step));
    assert!(reached.contains(&regular_step));
    let run_properties = mapping_property_names(&schema, run_step.as_str());
    for property in ["run", "if", "shell", "env"] {
        assert!(
            run_properties.contains(property),
            "run-step lacks {property}"
        );
    }
    let regular_properties = mapping_property_names(&schema, regular_step.as_str());
    for property in ["uses", "with", "env", "if"] {
        assert!(
            regular_properties.contains(property),
            "regular-step lacks {property}"
        );
    }
    let named_job = schema
        .reachable_definition_names(
            &definition_name(WORKFLOW_ROOT_DEFINITION_NAME),
            &path("jobs.build.steps.*"),
        )
        .expect("path resolves");
    assert_eq!(named_job, reached);
}

#[test]
fn action_manifest_root_lists_its_property_names() {
    let schema = action_manifest_schema();
    assert_eq!(
        mapping_property_names(&schema, ACTION_MANIFEST_ROOT_DEFINITION_NAME),
        BTreeSet::from(["description", "inputs", "name", "outputs", "runs"].map(str::to_owned))
    );
}

#[test]
fn composite_action_steps_reach_run_and_uses_step_definitions() {
    let schema = action_manifest_schema();
    let reached = schema
        .reachable_definition_names(
            &definition_name(ACTION_MANIFEST_ROOT_DEFINITION_NAME),
            &path("runs.steps.*"),
        )
        .expect("path resolves");
    assert_eq!(
        reached,
        BTreeSet::from([definition_name("run-step"), definition_name("uses-step")])
    );
}

#[test]
fn one_of_expands_to_leaf_alternatives_transitively() {
    let schema = workflow_schema();
    assert_eq!(
        schema
            .expand_alternatives(&definition_name("job"))
            .expect("job resolves"),
        BTreeSet::from([
            definition_name("job-factory"),
            definition_name("workflow-job")
        ])
    );
    assert_eq!(
        schema
            .expand_alternatives(&definition_name("steps-item"))
            .expect("steps-item resolves")
            .len(),
        6
    );
    assert_eq!(
        schema
            .expand_alternatives(&definition_name("run-step"))
            .expect("run-step resolves"),
        BTreeSet::from([definition_name("run-step")])
    );
    let manifest = action_manifest_schema();
    assert_eq!(
        manifest
            .expand_alternatives(&definition_name("runs"))
            .expect("runs resolves"),
        BTreeSet::from(
            [
                "composite-runs",
                "container-runs",
                "node-runs",
                "plugin-runs"
            ]
            .map(definition_name)
        )
    );
}

#[test]
fn queries_report_unknown_and_non_mapping_definitions() {
    let schema = workflow_schema();
    assert_eq!(
        schema.list_mapping_properties(&definition_name("no-such-definition")),
        Err(SchemaQueryError::UnknownDefinition {
            definition: definition_name("no-such-definition")
        })
    );
    assert_eq!(
        schema.list_mapping_properties(&definition_name("steps")),
        Err(SchemaQueryError::NotAMapping {
            definition: definition_name("steps")
        })
    );
    assert_eq!(
        schema.expand_alternatives(&definition_name("no-such-definition")),
        Err(SchemaQueryError::UnknownDefinition {
            definition: definition_name("no-such-definition")
        })
    );
}

#[test]
fn paths_through_missing_keys_reach_nothing() {
    let schema = workflow_schema();
    let reached = schema
        .reachable_definition_names(
            &definition_name(WORKFLOW_ROOT_DEFINITION_NAME),
            &path("no-such-key.*"),
        )
        .expect("path resolves");
    assert!(reached.is_empty());
}

#[test]
fn step_if_contexts_differ_between_workflow_and_composite_action() {
    let workflow_contexts = sole_reached_contexts(
        &workflow_schema(),
        WORKFLOW_ROOT_DEFINITION_NAME,
        "jobs.*.steps.*.if",
        "step-if",
    );
    let composite_contexts = sole_reached_contexts(
        &action_manifest_schema(),
        ACTION_MANIFEST_ROOT_DEFINITION_NAME,
        "runs.steps.*.if",
        "step-if",
    );
    for shared in [
        "github", "inputs", "strategy", "matrix", "steps", "job", "runner", "env",
    ] {
        assert!(
            workflow_contexts.contains(&named(shared)),
            "workflow lacks {shared}"
        );
        assert!(
            composite_contexts.contains(&named(shared)),
            "action lacks {shared}"
        );
    }
    assert!(workflow_contexts.contains(&named("vars")));
    assert!(workflow_contexts.contains(&named("needs")));
    assert!(!composite_contexts.contains(&named("vars")));
    assert!(!composite_contexts.contains(&named("needs")));
    assert!(composite_contexts.is_subset(&workflow_contexts));
}

#[test]
fn step_run_contexts_include_secrets_in_workflow_only() {
    let workflow_contexts = sole_reached_contexts(
        &workflow_schema(),
        WORKFLOW_ROOT_DEFINITION_NAME,
        "jobs.*.steps.*.run",
        "string-steps-context",
    );
    let composite_contexts = sole_reached_contexts(
        &action_manifest_schema(),
        ACTION_MANIFEST_ROOT_DEFINITION_NAME,
        "runs.steps.*.run",
        "string-steps-context",
    );
    assert!(workflow_contexts.contains(&named("secrets")));
    assert!(!composite_contexts.contains(&named("secrets")));
}

#[test]
fn nested_definitions_inherit_contexts_of_the_enclosing_definition() {
    let schema = workflow_schema();
    let step_env_own: BTreeSet<AllowedContext> = schema
        .resolve_definition(&definition_name("step-env"))
        .expect("step-env resolves")
        .allowed_contexts
        .iter()
        .cloned()
        .collect();
    assert!(!step_env_own.is_empty());
    let inherited = sole_reached_contexts(
        &schema,
        WORKFLOW_ROOT_DEFINITION_NAME,
        "jobs.*.steps.*.env.*",
        "string",
    );
    assert_eq!(inherited, step_env_own);
    assert!(
        schema
            .resolve_definition(&definition_name("string"))
            .is_none()
    );
}

#[test]
fn function_contexts_carry_argument_bounds() {
    let schema = workflow_schema();
    let step_if_contexts = sole_reached_contexts(
        &schema,
        WORKFLOW_ROOT_DEFINITION_NAME,
        "jobs.*.steps.*.if",
        "step-if",
    );
    assert!(step_if_contexts.contains(&function(
        "hashFiles",
        1,
        MaximumArgumentCount::Bounded(255)
    )));
    assert!(step_if_contexts.contains(&function("always", 0, MaximumArgumentCount::Bounded(0))));
    let job_if_contexts = sole_reached_contexts(
        &schema,
        WORKFLOW_ROOT_DEFINITION_NAME,
        "jobs.*.if",
        "job-if",
    );
    assert!(job_if_contexts.contains(&function("success", 0, MaximumArgumentCount::Unbounded)));
    assert!(job_if_contexts.contains(&function("failure", 0, MaximumArgumentCount::Unbounded)));
}

#[test]
fn allowed_context_text_parses_into_contexts_and_functions() {
    assert_eq!(AllowedContext::parse("github"), Some(named("github")));
    assert_eq!(
        AllowedContext::parse("hashFiles(1,255)"),
        Some(function("hashFiles", 1, MaximumArgumentCount::Bounded(255)))
    );
    assert_eq!(
        AllowedContext::parse("success(0,MAX)"),
        Some(function("success", 0, MaximumArgumentCount::Unbounded))
    );
    for malformed in [
        "", "f(", "f()", "f(1)", "f(a,2)", "f(3,2)", "(1,2)", "f(1,2)x", "a b",
    ] {
        assert_eq!(AllowedContext::parse(malformed), None, "{malformed}");
    }
}

#[test]
fn definition_shapes_carry_typed_fields() {
    let schema = workflow_schema();
    let non_empty = schema
        .resolve_definition(&definition_name("non-empty-string"))
        .expect("non-empty-string resolves");
    assert_eq!(
        non_empty.shape,
        DefinitionShape::String {
            constant: None,
            require_non_empty: true
        }
    );
    let jobs = schema
        .resolve_definition(&definition_name("jobs"))
        .expect("jobs resolves");
    let DefinitionShape::Mapping {
        properties,
        loose_entries,
    } = &jobs.shape
    else {
        panic!("jobs is a mapping");
    };
    assert!(properties.is_empty());
    let loose = loose_entries.as_ref().expect("jobs has loose entries");
    assert_eq!(loose.key_definition, definition_name("job-id"));
    assert_eq!(loose.value_definition, definition_name("job"));
    let strict_root = schema
        .resolve_definition(&definition_name(WORKFLOW_STRICT_ROOT_DEFINITION_NAME))
        .expect("strict root resolves");
    assert!(strict_root.description.is_some());
    let DefinitionShape::Mapping { properties, .. } = &strict_root.shape else {
        panic!("strict root is a mapping");
    };
    let on_property = properties
        .get(&PropertyName::new("on"))
        .expect("strict root has on");
    assert!(on_property.required);
    assert_eq!(on_property.value_definition, definition_name("on-strict"));
}

#[test]
fn unknown_definition_field_fails_loading_with_definition_and_field() {
    let text = mutated_workflow_text(|document| {
        document["definitions"][WORKFLOW_ROOT_DEFINITION_NAME]["surprise"] =
            serde_json::json!(true);
    });
    assert_eq!(
        GithubTemplateSchema::from_json_text(&text),
        Err(SchemaLoadError::UnknownField {
            location: SchemaLocation::Definition {
                definition: definition_name(WORKFLOW_ROOT_DEFINITION_NAME)
            },
            field: "surprise".to_owned()
        })
    );
}

#[test]
fn unknown_shape_field_fails_loading_with_definition_shape_and_field() {
    let text = mutated_workflow_text(|document| {
        document["definitions"]["non-empty-string"]["string"]["is-expression"] =
            serde_json::json!(true);
    });
    assert_eq!(
        GithubTemplateSchema::from_json_text(&text),
        Err(SchemaLoadError::UnknownField {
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
    let text = mutated_workflow_text(|document| {
        document["definitions"][WORKFLOW_STRICT_ROOT_DEFINITION_NAME]["mapping"]["properties"]["on"]
            ["deprecated"] = serde_json::json!(true);
    });
    assert_eq!(
        GithubTemplateSchema::from_json_text(&text),
        Err(SchemaLoadError::UnknownField {
            location: SchemaLocation::Property {
                definition: definition_name(WORKFLOW_STRICT_ROOT_DEFINITION_NAME),
                property: PropertyName::new("on")
            },
            field: "deprecated".to_owned()
        })
    );
}

#[test]
fn unknown_document_field_fails_loading() {
    let text = mutated_workflow_text(|document| {
        document["revision"] = serde_json::json!("x");
    });
    assert_eq!(
        GithubTemplateSchema::from_json_text(&text),
        Err(SchemaLoadError::UnknownField {
            location: SchemaLocation::Document,
            field: "revision".to_owned()
        })
    );
}

#[test]
fn definition_with_two_shapes_or_none_fails_loading() {
    let two_shapes = mutated_workflow_text(|document| {
        document["definitions"]["non-empty-string"]["boolean"] = serde_json::json!({});
    });
    assert_eq!(
        GithubTemplateSchema::from_json_text(&two_shapes),
        Err(SchemaLoadError::AmbiguousShape {
            definition: definition_name("non-empty-string"),
            shapes: vec![ShapeKind::String, ShapeKind::Boolean]
        })
    );
    let no_shape = mutated_workflow_text(|document| {
        document["definitions"]["non-empty-string"] = serde_json::json!({"description": "x"});
    });
    assert_eq!(
        GithubTemplateSchema::from_json_text(&no_shape),
        Err(SchemaLoadError::MissingShape {
            definition: definition_name("non-empty-string")
        })
    );
}

#[test]
fn malformed_context_and_loose_entries_fail_loading() {
    let malformed_context = mutated_workflow_text(|document| {
        document["definitions"]["step-if"]["context"] = serde_json::json!(["hashFiles(1,"]);
    });
    assert_eq!(
        GithubTemplateSchema::from_json_text(&malformed_context),
        Err(SchemaLoadError::MalformedAllowedContext {
            definition: definition_name("step-if"),
            text: "hashFiles(1,".to_owned()
        })
    );
    let half_loose = mutated_workflow_text(|document| {
        document["definitions"]["jobs"]["mapping"]
            .as_object_mut()
            .expect("jobs mapping is an object")
            .remove("loose-value-type");
    });
    assert_eq!(
        GithubTemplateSchema::from_json_text(&half_loose),
        Err(SchemaLoadError::IncompleteLooseEntries {
            definition: definition_name("jobs")
        })
    );
}

#[test]
fn malformed_json_reports_line_and_column() {
    assert_eq!(
        GithubTemplateSchema::from_json_text(indoc! {r#"
            {
              "definitions": }"#}),
        Err(SchemaLoadError::MalformedJson {
            line: 2,
            column: 18
        })
    );
}

#[test]
fn missing_schema_file_reports_path_and_error_kind() {
    let missing = upstream_checkouts::upstream_directory().join("absent.json");
    assert_eq!(
        GithubTemplateSchema::from_file(&missing),
        Err(SchemaLoadError::UnreadableFile {
            path: missing,
            error_kind: std::io::ErrorKind::NotFound
        })
    );
}
