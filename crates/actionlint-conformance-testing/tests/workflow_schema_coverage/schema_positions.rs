use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::MappingPosition;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaDefinitionPosition {
    pub document: DocumentKind,
    pub definition: &'static str,
    pub position: MappingPosition,
}

macro_rules! workflow {
    ($definition:literal, $position:expr $(,)?) => {
        SchemaDefinitionPosition {
            document: DocumentKind::Workflow,
            definition: $definition,
            position: $position,
        }
    };
}

macro_rules! manifest {
    ($definition:literal, $position:expr $(,)?) => {
        SchemaDefinitionPosition {
            document: DocumentKind::ActionManifest,
            definition: $definition,
            position: $position,
        }
    };
}

pub const SCHEMA_DEFINITION_POSITIONS: &[SchemaDefinitionPosition] = &[
    workflow!("workflow-root", MappingPosition::WorkflowRoot),
    workflow!("workflow-root-strict", MappingPosition::WorkflowRoot),
    workflow!("on-mapping", MappingPosition::Triggers),
    workflow!("on-mapping-strict", MappingPosition::Triggers),
    workflow!(
        "branch-protection-rule-mapping",
        MappingPosition::EventConfiguration
    ),
    workflow!("check-run-mapping", MappingPosition::EventConfiguration),
    workflow!("check-suite-mapping", MappingPosition::EventConfiguration),
    workflow!("discussion-mapping", MappingPosition::EventConfiguration),
    workflow!(
        "discussion-comment-mapping",
        MappingPosition::EventConfiguration
    ),
    workflow!("image-version-mapping", MappingPosition::EventConfiguration),
    workflow!("issue-comment-mapping", MappingPosition::EventConfiguration),
    workflow!("issues-mapping", MappingPosition::EventConfiguration),
    workflow!("label-mapping", MappingPosition::EventConfiguration),
    workflow!("merge-group-mapping", MappingPosition::EventConfiguration),
    workflow!("milestone-mapping", MappingPosition::EventConfiguration),
    workflow!("project-mapping", MappingPosition::EventConfiguration),
    workflow!("project-card-mapping", MappingPosition::EventConfiguration),
    workflow!(
        "project-column-mapping",
        MappingPosition::EventConfiguration
    ),
    workflow!("pull-request-mapping", MappingPosition::EventConfiguration),
    workflow!(
        "pull-request-review-mapping",
        MappingPosition::EventConfiguration
    ),
    workflow!(
        "pull-request-review-comment-mapping",
        MappingPosition::EventConfiguration
    ),
    workflow!(
        "pull-request-target-mapping",
        MappingPosition::EventConfiguration
    ),
    workflow!("push-mapping", MappingPosition::EventConfiguration),
    workflow!(
        "registry-package-mapping",
        MappingPosition::EventConfiguration
    ),
    workflow!("release-mapping", MappingPosition::EventConfiguration),
    workflow!("watch-mapping", MappingPosition::EventConfiguration),
    workflow!("workflow-run-mapping", MappingPosition::EventConfiguration),
    workflow!(
        "repository-dispatch-mapping",
        MappingPosition::RepositoryDispatchTrigger,
    ),
    workflow!("cron-mapping", MappingPosition::ScheduleEntry),
    workflow!(
        "workflow-call-mapping",
        MappingPosition::WorkflowCallTrigger,
    ),
    workflow!(
        "workflow-call-input-definition",
        MappingPosition::WorkflowCallInput,
    ),
    workflow!(
        "workflow-call-secret-mapping-definition",
        MappingPosition::WorkflowCallSecret,
    ),
    workflow!(
        "workflow-call-output-definition",
        MappingPosition::WorkflowCallOutput,
    ),
    workflow!(
        "workflow-dispatch-mapping",
        MappingPosition::WorkflowDispatchTrigger,
    ),
    workflow!(
        "workflow-dispatch-input",
        MappingPosition::WorkflowDispatchInput,
    ),
    workflow!("permissions-mapping", MappingPosition::Permissions),
    workflow!("workflow-defaults", MappingPosition::Defaults),
    workflow!("job-defaults", MappingPosition::Defaults),
    workflow!("workflow-defaults-run", MappingPosition::RunDefaults),
    workflow!("job-defaults-run", MappingPosition::RunDefaults),
    workflow!("concurrency-mapping", MappingPosition::Concurrency),
    workflow!("job-factory", MappingPosition::StepRunningJob),
    workflow!("workflow-job", MappingPosition::ReusableWorkflowCallJob),
    workflow!("strategy", MappingPosition::Strategy),
    workflow!("matrix", MappingPosition::Matrix),
    workflow!("runs-on-mapping", MappingPosition::RunsOn),
    workflow!(
        "job-environment-mapping",
        MappingPosition::DeploymentEnvironment,
    ),
    workflow!("container-mapping", MappingPosition::JobContainer),
    workflow!(
        "service-container-mapping",
        MappingPosition::ServiceContainer,
    ),
    workflow!(
        "container-registry-credentials",
        MappingPosition::ContainerCredentials,
    ),
    workflow!("snapshot-mapping", MappingPosition::Snapshot),
    workflow!("run-step", MappingPosition::RunScriptStep),
    workflow!("regular-step", MappingPosition::UsesActionStep),
    workflow!("wait-step", MappingPosition::WaitStep),
    workflow!("wait-all-step", MappingPosition::WaitAllStep),
    workflow!("cancel-step", MappingPosition::CancelStep),
    workflow!("parallel-step", MappingPosition::ParallelSteps),
    manifest!("action-root", MappingPosition::ActionManifestRoot),
    manifest!("input", MappingPosition::ActionInput),
    manifest!("output-definition", MappingPosition::ActionOutput),
    manifest!("container-runs", MappingPosition::ContainerActionRuns),
    manifest!("node-runs", MappingPosition::JavaScriptActionRuns),
    manifest!("plugin-runs", MappingPosition::PluginActionRuns),
    manifest!("composite-runs", MappingPosition::CompositeActionRuns),
    manifest!("run-step", MappingPosition::CompositeRunScriptStep),
    manifest!("uses-step", MappingPosition::CompositeUsesActionStep),
];
