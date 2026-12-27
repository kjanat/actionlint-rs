use actionlint_diagnostics::DistinctValues;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

use crate::inherited_environment::InheritedEnvironment;

pub const RUNTIME_ENVIRONMENT_NAMES: &[&str] = &[
    "CI",
    "GITHUB_ACTION",
    "GITHUB_ACTIONS",
    "GITHUB_ACTION_REF",
    "GITHUB_ACTION_REPOSITORY",
    "GITHUB_ACTOR",
    "GITHUB_ACTOR_ID",
    "GITHUB_API_URL",
    "GITHUB_BASE_REF",
    "GITHUB_ENV",
    "GITHUB_EVENT_NAME",
    "GITHUB_EVENT_PATH",
    "GITHUB_GRAPHQL_URL",
    "GITHUB_HEAD_REF",
    "GITHUB_JOB",
    "GITHUB_OUTPUT",
    "GITHUB_PATH",
    "GITHUB_REF",
    "GITHUB_REF_NAME",
    "GITHUB_REF_PROTECTED",
    "GITHUB_REF_TYPE",
    "GITHUB_REPOSITORY",
    "GITHUB_REPOSITORY_ID",
    "GITHUB_REPOSITORY_OWNER",
    "GITHUB_REPOSITORY_OWNER_ID",
    "GITHUB_RETENTION_DAYS",
    "GITHUB_RUN_ATTEMPT",
    "GITHUB_RUN_ID",
    "GITHUB_RUN_NUMBER",
    "GITHUB_SERVER_URL",
    "GITHUB_SHA",
    "GITHUB_STATE",
    "GITHUB_STEP_SUMMARY",
    "GITHUB_TRIGGERING_ACTOR",
    "GITHUB_WORKFLOW",
    "GITHUB_WORKFLOW_REF",
    "GITHUB_WORKFLOW_SHA",
    "GITHUB_WORKSPACE",
    "RUNNER_ARCH",
    "RUNNER_DEBUG",
    "RUNNER_ENVIRONMENT",
    "RUNNER_NAME",
    "RUNNER_OS",
    "RUNNER_TEMP",
    "RUNNER_TOOL_CACHE",
];

const COMPOSITE_ONLY_RUNTIME_ENVIRONMENT_NAMES: &[&str] = &["GITHUB_ACTION_PATH"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunScriptEnvironmentNames {
    pub names: Vec<String>,
    pub complete: bool,
}

pub fn run_script_environment_names(
    environment: &InheritedEnvironment<'_>,
    in_a_composite_action: bool,
) -> RunScriptEnvironmentNames {
    let mut complete = matches!(environment, InheritedEnvironment::Known { .. });
    let mut names: Vec<String> = Vec::new();
    for block in environment.blocks() {
        let Templated::Literal(mapping) = block.variables() else {
            complete = false;
            continue;
        };
        for entry in &mapping.value.entries {
            match entry {
                TemplatedMappingEntry::Named { name, .. } => names.push(name.value.clone()),
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => complete = false,
            }
        }
    }
    let runtime = RUNTIME_ENVIRONMENT_NAMES.iter().chain(
        COMPOSITE_ONLY_RUNTIME_ENVIRONMENT_NAMES
            .iter()
            .filter(|_| in_a_composite_action),
    );
    names.extend(runtime.map(|name| (*name).to_owned()));
    let mut unique = DistinctValues::default();
    for name in names {
        unique.add(name);
    }
    RunScriptEnvironmentNames {
        names: unique.into_vec(),
        complete,
    }
}
