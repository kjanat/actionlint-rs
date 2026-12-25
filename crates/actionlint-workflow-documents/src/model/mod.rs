mod action_manifest;
mod document;
mod execution_settings;
mod github_key_tables;
mod jobs;
mod permission_scopes;
mod positions;
mod source_values;
mod step_sequences;
mod steps;
mod text_source_map;
mod triggers;
mod uses_reference;

pub use action_manifest::{
    ActionExecution, ActionInput, ActionManifest, ActionOutput, ActionOutputValue, ActionRuns,
    BRANDING_COLOR_NAMES, Branding, BrandingColor, BrandingColorName, CompositeExecution,
    ContainerExecution, ContainerImageSource, JavaScriptExecution, NodeRuntime, PluginExecution,
};
pub use document::{
    Document, DocumentKind, StepSequence, StepSequenceItems, StepSequenceOwner, Workflow,
};
pub use execution_settings::{
    CacheMode, Concurrency, ConcurrencyConfiguration, ConcurrencyQueue, Container,
    ContainerConfiguration, ContainerCredentials, Defaults, DeploymentEnvironment,
    EnvironmentVariableEntry, EnvironmentVariables, Matrix, MatrixCombination, PermissionGrant,
    PermissionLevel, PermissionScope, Permissions, RunDefaults, RunsOn, ScopePermission, Services,
    Snapshot, SnapshotVersion, Strategy,
};
pub(crate) use github_key_tables::{COMPOSITE_STEP_KIND_KEYS, STEP_KIND_KEYS};
pub use github_key_tables::{
    activity_types_of, configuration_keys_of, recognised_keys, required_keys,
};
pub use jobs::{
    CalledWorkflowSecrets, Job, JobKind, JobNeeds, JobOutputs, Jobs, ReusableWorkflowCallJob,
    StepList, StepRunningJob,
};
pub use permission_scopes::{PERMISSION_SCOPES, permission_levels_of, permission_scope_name};
pub use positions::{
    AliasUseSite, ComputedKeyEntry, MappingPosition, ResemblanceToAnAbsentDocumentedKey,
    UnknownKey, UnrecognizedContent,
};
pub use source_values::{
    ComputedKey, Condition, DeclarationSection, EmbeddedExpression, ExpressionDelimiters,
    InterpolatedSegment, InterpolatedText, LiteralActionInput, MappingKey, RawMappingEntry,
    RawValue, RawValueKind, ScalarValue, Spanned, Templated, TemplatedMapping,
    TemplatedMappingEntry,
};
pub use step_sequences::{step_sequences_of, steps_in_sequence};
pub use steps::{
    CancelBackgroundStep, ParallelSteps, RunScriptStep, Step, StepExecution,
    StepExecutionCandidate, StepInputs, StepSequenceItem, UsesActionStep, WaitAllValue,
    WaitForAllBackgroundSteps, WaitForBackgroundSteps,
};
pub use text_source_map::{TextSourceMap, TextSourceOrigin, TextSourceSegment, TextWithSourceMap};
pub use triggers::{
    ACTIVITY_TYPE_NAMES, ActivityType, ActivityTypeEntry, ActivityTypes, ParsedFilterPattern,
    RepositoryDispatchConfiguration, ScheduleEntries, ScheduleEntry, TRIGGER_EVENT_NAMES, Trigger,
    TriggerConfiguration, TriggerEvent, TriggerEventName, TriggerFilter, TriggerFilterKind,
    TriggerFilterPattern, TriggerForm, Triggers, WebhookTriggerConfiguration,
    WorkflowCallConfiguration, WorkflowCallInput, WorkflowCallInputType, WorkflowCallOutput,
    WorkflowCallSecret, WorkflowDispatchConfiguration, WorkflowDispatchInput,
    WorkflowDispatchInputDefinition, WorkflowDispatchInputProperties, WorkflowDispatchInputType,
    WorkflowDispatchInputs, WorkflowDispatchInputsEntry,
};
pub use uses_reference::{
    ActionHost, HostScheme, RepositoryReference, RepositoryReferenceDefect, UnknownUsesReason,
    UnresolvableRepositoryReference, UsesOccurrenceIndex, UsesReference, UsesSpecification,
    is_full_commit_object_id,
};
