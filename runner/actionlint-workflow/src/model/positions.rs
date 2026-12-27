use actionlint_diagnostics::source_text::Span;

use crate::model::source_values::MappingKey;
use crate::model::source_values::RawValue;
use crate::model::source_values::Spanned;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MappingPosition {
    WorkflowRoot,
    Triggers,
    EventConfiguration,
    ScheduleEntry,
    WorkflowCallTrigger,
    WorkflowCallInput,
    WorkflowCallSecret,
    WorkflowCallOutput,
    WorkflowDispatchTrigger,
    WorkflowDispatchInput,
    RepositoryDispatchTrigger,
    Permissions,
    Defaults,
    RunDefaults,
    Concurrency,
    StepRunningJob,
    ReusableWorkflowCallJob,
    Strategy,
    Matrix,
    RunsOn,
    DeploymentEnvironment,
    JobContainer,
    ServiceContainer,
    ContainerCredentials,
    Snapshot,
    RunScriptStep,
    UsesActionStep,
    WaitStep,
    WaitAllStep,
    CancelStep,
    ParallelSteps,
    UndeterminedStep,
    ActionManifestRoot,
    ActionInput,
    ActionOutput,
    ContainerActionRuns,
    JavaScriptActionRuns,
    CompositeActionRuns,
    PluginActionRuns,
    UndeterminedActionRuns,
    Branding,
    CompositeRunScriptStep,
    CompositeUsesActionStep,
    UndeterminedCompositeStep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownKey {
    pub position: MappingPosition,
    pub key: Spanned<String>,
    pub value_span: Span,
    pub resemblance_to_an_absent_documented_key: ResemblanceToAnAbsentDocumentedKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResemblanceToAnAbsentDocumentedKey {
    NoAbsentDocumentedKeyWithinOneEdit,
    OneEditFromAnAbsentDocumentedKey { documented_key: &'static str },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComputedKeyEntry {
    pub position: MappingPosition,
    pub key: MappingKey,
    pub value: RawValue,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct UnrecognizedContent {
    pub unknown_keys: Vec<UnknownKey>,
    pub computed_keys: Vec<ComputedKeyEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AliasUseSite {
    pub alias: Span,
    pub anchored_node: Span,
}
