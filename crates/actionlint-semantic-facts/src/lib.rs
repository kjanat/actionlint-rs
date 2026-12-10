mod call_graph;
mod context_property_tables;
mod context_typing;
mod event_payload_shapes;
mod event_payload_table;
mod event_payload_typing;
mod expression_occurrences;
mod inherited_environment;
mod job_graph;
mod matrix_domains;
mod outputs_of_unavailable_callees;
mod runner_knowledge;
mod semantic_facts;
mod static_conditions;
mod step_sites;
mod taint;

pub use crate::call_graph::{
    CacheModeGrant, CallableInput, CallableInterface, CallableSecret, CallerGrants,
    PermissionGrant, WorkflowCallSite, WorkflowCallTrigger, WorkflowInvocation,
    workflow_call_configuration, workflow_call_sites_of,
};
pub use crate::event_payload_typing::{
    EventPayloadCoverage, UntypedEventPayload, declared_event_names, event_payload_coverage,
};
pub use crate::expression_occurrences::{
    ConditionOccurrence, ExpressionMeaning, ExpressionOccurrence, ExpressionOwner,
    ExpressionPlacement, FilledValueDefinition,
};
pub use crate::inherited_environment::InheritedEnvironment;
pub use crate::job_graph::{
    JobGraph, JobGraphEntry, UnsatisfiedNeed, UnsatisfiedNeedReason, job_graph_of,
};
pub use crate::matrix_domains::{
    MatrixDomains, MatrixKeyDomain, MatrixKeyPresence, MatrixKeyValues, matrix_domains_of,
};
pub use crate::outputs_of_unavailable_callees::unavailable_references_behind_output_reads;
pub use crate::runner_knowledge::{
    RunnerHosting, RunnerKnowledge, RunnerOperatingSystem, RunnerPlatform, runner_knowledge_of_job,
    runner_operating_system_of_job,
};
pub use crate::semantic_facts::{
    EffectiveShell, EffectiveWorkingDirectory, ExpressionInputValue, SemanticFacts, SettingOrigin,
    StepSequenceInvocation, UndeterminedShell, WorkspaceCheckout,
};
pub use crate::static_conditions::{StaticCondition, static_condition};
pub use crate::step_sites::{StepPosition, StepSite, steps_of_sequence_owner};
pub use crate::taint::{
    TaintSource, TaintedValue, ValueShape, tainted_values_in_rendered_text,
    tainted_values_reaching_result,
};
