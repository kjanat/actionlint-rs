use crate::value_types::ObjectType;
use crate::value_types::ValueType;

/// The property tables follow `BuiltinGlobalVariableTypes` in the Go implementation.
///
/// - [`variable_types.go`, line 11][variable-types]
///
/// [variable-types]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/contexts/variable_types.go#L11
const GITHUB_STRING_PROPERTIES: &[&str] = &[
    "action",
    "action_path",
    "action_ref",
    "action_repository",
    "action_status",
    "actor",
    "actor_id",
    "api_url",
    "artifacts",
    "artifacts_list",
    "base_ref",
    "env",
    "event_name",
    "event_path",
    "graphql_url",
    "head_ref",
    "job",
    "output",
    "path",
    "ref",
    "ref_name",
    "ref_type",
    "repository",
    "repository_id",
    "repository_owner",
    "repository_owner_id",
    "repository_visibility",
    "repositoryUrl",
    "retention_days",
    "run_attempt",
    "run_id",
    "run_number",
    "secret_source",
    "server_url",
    "sha",
    "state",
    "step_summary",
    "token",
    "triggering_actor",
    "workflow",
    "workflow_ref",
    "workflow_sha",
    "workspace",
];

const RUNNER_STRING_PROPERTIES: &[&str] = &[
    "name",
    "os",
    "arch",
    "temp",
    "tool_cache",
    // JobExtension.cs:215 sets runner.workspace to the pipeline directory.
    "workspace",
    "debug",
    "environment",
];

const JOB_STRING_PROPERTIES: &[&str] = &[
    "status",
    "workflow_file_path",
    "workflow_ref",
    "workflow_repository",
    "workflow_sha",
];

const GITHUB_SUPPLIED_SECRETS: &[&str] =
    &["GITHUB_TOKEN", "ACTIONS_STEP_DEBUG", "ACTIONS_RUNNER_DEBUG"];

fn string_properties(object: ObjectType, names: &[&'static str]) -> ObjectType {
    object.with_properties(names.iter().map(|name| (*name, ValueType::String)))
}

pub fn github_context_type() -> ValueType {
    github_context_type_with_event(ObjectType::loose().into_value_type())
}

pub fn github_context_type_with_event(event: ValueType) -> ValueType {
    string_properties(ObjectType::strict(), GITHUB_STRING_PROPERTIES)
        .with_property("artifact_cache_size_limit", ValueType::Number)
        .with_property("ref_protected", ValueType::Boolean)
        .with_property("event", event)
        .into_value_type()
}

pub fn runner_context_type() -> ValueType {
    string_properties(ObjectType::strict(), RUNNER_STRING_PROPERTIES).into_value_type()
}

pub fn job_context_type() -> ValueType {
    let container = string_properties(ObjectType::strict(), &["id", "network"]);
    let service = string_properties(ObjectType::strict(), &["id", "network"]).with_property(
        "ports",
        ObjectType::map_of(ValueType::String).into_value_type(),
    );
    string_properties(ObjectType::strict(), JOB_STRING_PROPERTIES)
        .with_property("check_run_id", ValueType::Number)
        .with_property("container", container.into_value_type())
        .with_property(
            "services",
            ObjectType::map_of(service.into_value_type()).into_value_type(),
        )
        .into_value_type()
}

pub fn strategy_context_type() -> ValueType {
    ObjectType::loose()
        .with_property("fail-fast", ValueType::Boolean)
        .with_property("job-index", ValueType::Number)
        .with_property("job-total", ValueType::Number)
        .with_property("max-parallel", ValueType::Number)
        .into_value_type()
}

pub fn secrets_context_type() -> ValueType {
    string_properties(
        ObjectType::map_of(ValueType::String),
        GITHUB_SUPPLIED_SECRETS,
    )
    .into_value_type()
}

pub fn string_map_type() -> ValueType {
    ObjectType::map_of(ValueType::String).into_value_type()
}
