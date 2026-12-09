mod action_branding;
mod action_identifiers;
mod action_input_deprecation;
mod action_lifecycle_condition;
mod action_runtime;
mod cache_call_unrestricted;
mod cache_operation;
mod cache_write_untrusted;
mod case_insensitive_conditions;
mod coercion;
mod collection_comparison;
mod composite_action_output_value;
mod concurrency_group;
mod container_action_override_precedence;
mod container_action_runner;
mod container_credentials;
mod container_image;
mod container_runner;
mod context_availability;
mod cron_expression;
mod cron_schedule;
mod deprecated_commands;
mod deprecated_input;
mod duplicate_workflow_name;
mod empty_defaults;
mod empty_job;
mod empty_run;
mod empty_triggers;
mod environment_variable_names;
#[cfg(feature = "shellcheck")]
mod errexit_status;
mod events;
mod executable_bit;
mod expression_call;
mod expression_reference;
mod expression_rule_support;
mod expression_syntax;
mod expression_type;
mod github_probe_runs;
mod glob;
#[cfg(test)]
mod glob_tests;
mod identifier_validation;
mod if_condition;
mod inserted_mapping;
#[cfg(feature = "shellcheck")]
mod invalid_output_file;
mod job_id;
mod job_needs;
mod job_timeout;
mod join_literal;
mod local_action_pre_hook;
mod mapping_position_names;
mod matrix;
mod missing_file;
mod missing_local_action;
mod missing_permissions;
mod misspelled_action_metadata_key;
mod mixed_type_comparisons;
mod mixed_type_matrix_filters;
mod numeric_values;
mod object_rendered_as_text;
mod parallel_steps;
mod permission_levels;
mod permissions;
mod pinned_sources;
mod repository_name_references;
mod required_input;
mod reusable_workflow_path;
mod run_script_source_span;
mod runner_label;
mod runner_label_patterns;
mod script_injection;
mod script_interpolation;
mod script_shell;
mod shell_name;
#[cfg(feature = "shellcheck")]
mod shellcheck_scripts;
#[cfg(feature = "shellcheck")]
mod skipped_script_explanation;
mod snapshot_version_pattern;
mod step_id;
mod step_local_env_reference;
mod step_name_truncated_in_job_log;
mod string_conditions;
mod suspicious_expression_support;
mod swapped_starts_with_ends_with_arguments;
mod symbolic_link_workflow;
mod syntax_check;
#[cfg(test)]
mod syntax_check_tests;
mod trigger_trust;
mod uncancellable_condition;
mod unknown_input;
mod unpinned_reference;
mod unreadable_local_file;
mod unsound_ternary;
mod uses_reference;
mod vendor_lock_in;
mod workflow_call;
mod workflow_call_interface;
#[cfg(feature = "shellcheck")]
mod workflow_command_syntax;
mod workflow_dispatch_input;
mod workflow_entry_job;
mod workflow_run_names;
mod yaml_syntax_codes;
mod yaml_syntax_problem_wording;
#[cfg(test)]
mod yaml_syntax_problem_wording_tests;

use actionlint_diagnostic::{DiagnosticWording, InvalidIdentifier, RuleId};
use actionlint_glob_matching::FilterPatternProblemKind;
use actionlint_rule_api::{InvalidRuleDeclaration, Rule, RuleSet};
use actionlint_suppression_policy::{RuleEnablement, RuleState};
use actionlint_yaml_syntax::YamlSyntaxProblemKind;

pub use crate::action_branding::{ActionBrandingCheck, UNKNOWN_BRANDING_ICON};
pub use crate::action_identifiers::{
    ActionInputId, ActionOutputId, INVALID_ACTION_INPUT_ID, INVALID_ACTION_OUTPUT_ID,
};
pub use crate::action_input_deprecation::{ActionInputDeprecation, EMPTY_DEPRECATION_MESSAGE};
pub use crate::action_lifecycle_condition::{
    ActionLifecycleCondition, POST_IF_WITHOUT_POST, PRE_IF_WITHOUT_PRE,
};
pub use crate::action_runtime::{ActionRuntime, RUNTIME_REPLACED_BY_NODE24};
pub use crate::cache_call_unrestricted::{
    CacheCallUnrestricted, REUSABLE_WORKFLOW_CALL_WITHOUT_CACHE_MODE,
};
pub use crate::cache_operation::{CACHE_OPERATION_BLOCKED_BY_CACHE_MODE, CacheOperation};
pub use crate::cache_write_untrusted::{CACHE_WRITES_ON_LOW_TRUST_TRIGGER, CacheWriteUntrusted};
pub use crate::case_insensitive_conditions::{
    CASE_INSENSITIVE_IDENTITY_COMPARISON, CaseInsensitiveConditions,
};
pub use crate::coercion::{ARGUMENT_CONVERTED_TO_STRING, COMPARISON_RELIES_ON_COERCION, Coercion};
pub use crate::collection_comparison::{COLLECTION_IDENTITY_COMPARISON, CollectionComparison};
pub use crate::composite_action_output_value::{
    COMPOSITE_OUTPUT_WITHOUT_VALUE, CompositeActionOutputValue,
};
pub use crate::concurrency_group::{
    CONCURRENCY_GROUP_TOO_LONG, ConcurrencyGroup, MISSING_CONCURRENCY_GROUP,
    QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS,
};
pub use crate::container_action_override_precedence::{
    ContainerActionOverridePrecedence, MANIFEST_COMMAND_OVERRIDES_INPUT,
};
pub use crate::container_action_runner::{
    CONTAINER_ACTION_ON_RUNNER_WITHOUT_DOCKER_DAEMON, CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX,
    ContainerActionRunner,
};
pub use crate::container_credentials::{
    ContainerCredentials, HARDCODED_CONTAINER_PASSWORD, INCOMPLETE_REGISTRY_CREDENTIALS,
};
pub use crate::container_image::{
    ContainerImage, EMPTY_IMAGE_AFTER_DOCKER_PREFIX, JOB_CONTAINER_MAPPING_WITHOUT_IMAGE_KEY,
    SERVICE_CONTAINER_WITHOUT_IMAGE,
};
pub use crate::container_runner::{
    CONTAINER_ON_RUNNER_WITHOUT_DOCKER_DAEMON, CONTAINER_ON_RUNNER_WITHOUT_LINUX, ContainerRunner,
};
pub use crate::context_availability::{
    CONTEXT_NOT_AVAILABLE, ContextAvailability, FUNCTION_NOT_AVAILABLE,
};
pub use crate::cron_schedule::{
    CronSchedule, INVALID_CRON_EXPRESSION, SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES,
    UNKNOWN_TIME_ZONE,
};
pub use crate::deprecated_commands::{DEPRECATED_WORKFLOW_COMMAND, DeprecatedCommands};
pub use crate::deprecated_input::{DEPRECATED_INPUT_SUPPLIED, DeprecatedInput};
pub use crate::duplicate_workflow_name::{DuplicateWorkflowName, WORKFLOW_NAME_USED_TWICE};
pub use crate::empty_defaults::{DEFAULTS_WITHOUT_SETTING, EmptyDefaults};
pub use crate::empty_job::{EmptyJob, JOB_WITHOUT_STEPS};
pub use crate::empty_run::{EMPTY_RUN_SCRIPT, EmptyRun};
pub use crate::empty_triggers::{EmptyTriggers, WORKFLOW_WITHOUT_TRIGGERS};
pub use crate::environment_variable_names::{
    EnvironmentVariableNames, INVALID_ENVIRONMENT_VARIABLE_NAME,
    invalid_environment_variable_name_wording,
};
#[cfg(feature = "shellcheck")]
pub use crate::errexit_status::{ErrexitStatus, STATUS_READ_AFTER_ERREXIT_COMMAND};
pub use crate::events::{
    ACTIVITY_TYPE_NOT_OF_EVENT, EMPTY_WORKFLOWS_FILTER, Events, FILTER_NOT_OF_EVENT,
    FILTER_WITH_ITS_IGNORE_FILTER, SCHEDULE_WITHOUT_ENTRIES, TOO_MANY_WORKFLOW_DISPATCH_INPUTS,
    WORKFLOW_RUN_WITHOUT_WORKFLOWS,
};
pub use crate::executable_bit::{ExecutableBit, SCRIPT_WITHOUT_EXECUTABLE_BIT};
pub use crate::expression_call::{
    ExpressionCall, FORMAT_STRING_DEFECT, FUNCTION_NAME_WITHOUT_CALL, INVALID_JSON_ARGUMENT,
    JSON_MEMBER_COLLISION, PERMISSIVE_JSON_ARGUMENT, UNREFERENCED_FORMAT_ARGUMENT,
    WRONG_ARGUMENT_COUNT,
};
pub use crate::expression_reference::{
    ExpressionReference, INVALID_CONFIGURATION_VARIABLE_NAME, UNDOCUMENTED_EVENT_PROPERTY,
    UNKNOWN_CONFIGURATION_VARIABLE, UNKNOWN_CONTEXT, UNKNOWN_FUNCTION, UNKNOWN_PROPERTY,
    UNKNOWN_SECRET,
};
pub use crate::expression_syntax::{
    EXPRESSION_EXCEEDS_MAXIMUM_LENGTH, ExpressionSyntax, INVALID_EXPRESSION_SYNTAX,
};
pub use crate::expression_type::{
    ARGUMENT_CONTENT_UNUSED, ARGUMENT_TYPE_MISMATCH, ExpressionType, OPERAND_TYPE_MISMATCH,
    RESULT_TYPE_MISMATCH,
};
pub use crate::github_probe_runs::GITHUB_PROBE_MEASUREMENTS;
pub use crate::glob::{
    FILTER_PATTERN_THAT_MATCHES_NOTHING, Glob, INVALID_FILTER_PATTERN, NO_INCLUDING_FILTER_PATTERN,
};
pub use crate::if_condition::{
    CONSTANT_FALSE_CONDITION, CONSTANT_TRUE_CONDITION, IfCondition, TEXT_AROUND_EXPRESSION,
};
pub use crate::inserted_mapping::{EMPTY_KEY_IN_INSERTED_MAPPING, InsertedMapping};
#[cfg(feature = "shellcheck")]
pub use crate::invalid_output_file::{
    DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER, DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER,
    InvalidOutputFile, LINE_WITHOUT_A_RECORD_FORM,
};
pub use crate::job_id::{INVALID_JOB_ID, JobId, RESERVED_JOB_ID_PREFIX};
pub use crate::job_needs::{
    JobNeedsCheck, NEEDS_DEPENDENCY_CYCLE, NEEDS_JOB_THAT_NEVER_STARTS, NEEDS_UNKNOWN_JOB,
};
pub use crate::job_timeout::{
    JOB_WITHOUT_TIMEOUT, JobTimeout, JobTimeoutLimits, TIMEOUT_ABOVE_CONFIGURED_MAXIMUM,
    TIMEOUT_BELOW_CONFIGURED_MINIMUM, TimeoutMinimumAboveMaximum, TimeoutMinutes,
};
pub use crate::join_literal::{JOIN_OF_STRING_LITERAL, JoinLiteral};
pub use crate::local_action_pre_hook::{LocalActionPreHook, PRE_HOOK_OF_LOCAL_ACTION_SKIPPED};
pub use crate::matrix::{
    DUPLICATE_MATRIX_VALUE, EMPTY_MATRIX_EXCLUDE_ENTRY, EMPTY_MATRIX_INCLUDE_ENTRY,
    EMPTY_MATRIX_VECTOR, EXCLUDE_MATCHES_NO_COMBINATION, MATRIX_WITHOUT_VECTOR, Matrix,
    UNKNOWN_MATRIX_EXCLUDE_KEY,
};
pub use crate::missing_file::{
    EXECUTION_FILE_IS_UNBUILT_OUTPUT, EXECUTION_FILE_MISSING, MissingFile,
};
pub use crate::missing_local_action::{
    LOCAL_ACTION_BEFORE_CHECKOUT, LOCAL_ACTION_NOT_FOUND, MissingLocalAction,
};
pub use crate::missing_permissions::{JOB_WITHOUT_PERMISSIONS, MissingPermissions};
pub use crate::misspelled_action_metadata_key::{
    KEY_ONE_EDIT_FROM_DOCUMENTED_KEY, MisspelledActionMetadataKey,
};
pub use crate::mixed_type_comparisons::{
    MixedTypeComparisons, STRING_COMPARED_WITH_NUMBER_OR_BOOLEAN,
};
pub use crate::mixed_type_matrix_filters::{
    MATRIX_FILTER_COMPARES_DIFFERENT_TYPES, MixedTypeMatrixFilters,
};
pub use crate::numeric_values::{
    MAX_PARALLEL_NOT_POSITIVE, MAX_PARALLEL_OUT_OF_RANGE, MAX_PARALLEL_TRUNCATED, NumericValues,
    TRAILING_ZERO_FLOAT,
};
pub use crate::object_rendered_as_text::{OBJECT_OR_ARRAY_IN_TEXT, ObjectRenderedAsText};
pub use crate::parallel_steps::{
    BACKGROUND_INSIDE_PARALLEL_GROUP, NESTED_PARALLEL_GROUP, ParallelSteps,
    REFERENCE_TO_RESERVED_STEP_ID, REFERENCE_TO_STEP_NOT_IN_BACKGROUND, REFERENCE_TO_UNKNOWN_STEP,
    STEP_REFERENCES_ITSELF, WAIT_ALL_SET_TO_FALSE, WAIT_OR_CANCEL_INSIDE_PARALLEL_GROUP,
};
pub use crate::permissions::{INVALID_PERMISSION_LEVEL, Permissions, UNKNOWN_PERMISSION_SCOPE};
pub use crate::repository_name_references::RepositoryNames;
pub use crate::required_input::{REQUIRED_INPUT_NOT_SUPPLIED, RequiredInput};
pub use crate::reusable_workflow_path::{
    JOB_USES_NAMES_NO_WORKFLOW, REUSABLE_WORKFLOW_NOT_A_YAML_FILE,
    REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY, ReusableWorkflowPath,
};
pub use crate::runner_label::{
    CONFLICTING_RUNNER_LABELS, EMPTY_RUNNER_LABEL_LIST, INVALID_RUNNER_GROUP_NAME,
    RepositoryRunnerLabels, RunnerLabel, UNKNOWN_RUNNER_LABEL,
};
pub use crate::runner_label_patterns::{
    RunnerLabelPattern, RunnerLabelPatternProblem, parse_runner_label_pattern,
};
pub use crate::script_injection::{SECRET_INTERPOLATION, ScriptInjection, UNTRUSTED_INTERPOLATION};
pub use crate::script_interpolation::{
    SCALAR_OUTSIDE_DATA_ARGUMENT, ScriptInterpolation, VALUE_MAY_CHANGE_SCRIPT_SYNTAX,
};
pub use crate::script_shell::{ScriptShell, UncheckedScriptShell, posix_shell_invocation};
pub use crate::shell_name::{
    SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER, ShellName, UNKNOWN_SHELL_NAME,
};
#[cfg(feature = "shellcheck")]
pub use crate::shellcheck_scripts::{
    RunScriptDiagnostics, SHELLCHECK_ERROR, SHELLCHECK_INFORMATION, SHELLCHECK_STYLE,
    SHELLCHECK_WARNING, ShellCheckScripts,
};
pub use crate::snapshot_version_pattern::{
    INVALID_SNAPSHOT_VERSION_PATTERN, SnapshotVersionPattern,
};
pub use crate::step_id::{DUPLICATE_STEP_ID, INVALID_STEP_ID, RESERVED_STEP_ID_PREFIX, StepId};
pub use crate::step_local_env_reference::{
    ENV_DECLARED_ONLY_BY_AN_EARLIER_STEP, StepLocalEnvReference,
};
pub use crate::step_name_truncated_in_job_log::{
    STEP_NAME_WIDER_THAN_JOB_LOG_LINE, StepNameTruncatedInJobLog,
};
pub use crate::string_conditions::{BARE_STRING_CONDITION, StringConditions};
pub use crate::swapped_starts_with_ends_with_arguments::{
    LITERAL_SEARCHED_FOR_COMPUTED_AFFIX, SwappedStartsWithEndsWithArguments,
};
pub use crate::symbolic_link_workflow::{SymbolicLinkWorkflow, WORKFLOW_FILE_IS_SYMBOLIC_LINK};
pub use crate::syntax_check::SyntaxCheck;
pub use crate::uncancellable_condition::{JOB_RUNS_AFTER_CANCELLATION, UncancellableCondition};
pub use crate::unknown_input::{INPUT_NOT_DECLARED_BY_ACTION, UnknownInput};
pub use crate::unpinned_reference::{
    ACTION_NOT_PINNED_TO_COMMIT, CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST,
    REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT, UnpinnedReference,
};
pub use crate::unreadable_local_file::{
    LOCAL_ACTION_UNREADABLE, LOCAL_WORKFLOW_UNREADABLE, UnreadableLocalFile,
};
pub use crate::unsound_ternary::{FALSY_MIDDLE_OPERAND, UnsoundTernary};
pub use crate::uses_reference::{
    UNRESOLVABLE_REPOSITORY_REFERENCE, UNRESOLVABLE_REUSABLE_WORKFLOW_REFERENCE, UsesReferenceCheck,
};
pub use crate::vendor_lock_in::{REPOSITORY_URL_IN_USES, VendorLockIn};
pub use crate::workflow_call::{
    CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS, INPUT_NOT_DECLARED_BY_WORKFLOW,
    MAXIMUM_NESTED_REUSABLE_WORKFLOW_CALLS, REQUIRED_SECRET_NOT_SUPPLIED,
    REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED, REUSABLE_WORKFLOW_NESTED_TOO_DEEPLY,
    SECRET_NOT_DECLARED_BY_WORKFLOW, WorkflowCall,
};
pub use crate::workflow_call_interface::{
    DEFAULT_DOES_NOT_MATCH_INPUT_TYPE, DEFAULT_OF_REQUIRED_INPUT, DEFAULT_READS_UNSET_INPUT,
    WorkflowCallInterfaceCheck,
};
#[cfg(feature = "shellcheck")]
pub use crate::workflow_command_syntax::{
    UNKNOWN_WORKFLOW_COMMAND, WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR, WorkflowCommandSyntax,
};
pub use crate::workflow_dispatch_input::{
    CHOICE_WITHOUT_OPTIONS, DEFAULT_NOT_AMONG_OPTIONS, DISPATCH_DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
    DUPLICATE_CHOICE_OPTION, OPTIONS_WITHOUT_CHOICE_TYPE, WorkflowDispatchInputCheck,
};
pub use crate::workflow_entry_job::{NO_JOB_WITHOUT_NEEDS, WorkflowEntryJob};
pub use crate::workflow_run_names::{
    WORKFLOW_PATTERN_MATCHES_NO_WORKFLOW, WORKFLOW_PATTERNS_EXCLUDE_EVERY_WORKFLOW,
    WorkflowRunNames,
};

pub fn filter_pattern_problem_message(problem: FilterPatternProblemKind) -> String {
    glob::filter_problem_description(problem)
}

pub fn yaml_syntax_problem_wording(kind: &YamlSyntaxProblemKind) -> DiagnosticWording {
    yaml_syntax_problem_wording::yaml_syntax_problem_wording(kind).1
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuiltinRuleInputs {
    pub repository_runner_labels: RepositoryRunnerLabels,
    pub repository_variables: RepositoryNames,
    pub repository_secrets: RepositoryNames,
    pub job_timeout_limits: JobTimeoutLimits,
}

pub fn builtin_rule_set() -> Result<RuleSet, InvalidRuleDeclaration> {
    builtin_rule_set_with_inputs(BuiltinRuleInputs::default())
}

pub fn builtin_rule_set_with_inputs(
    inputs: BuiltinRuleInputs,
) -> Result<RuleSet, InvalidRuleDeclaration> {
    let rules = RuleSet::new()
        .with_rule(SyntaxCheck)?
        .with_rule(UnpinnedReference)?
        .with_rule(CronSchedule)?
        .with_rule(ShellName)?
        .with_rule(UnknownInput)?
        .with_rule(RequiredInput)?
        .with_rule(WorkflowCall)?;
    with_shellcheck(rules)?
        .with_rule(ExecutableBit)?
        .with_rule(ExpressionSyntax)?
        .with_rule(ExpressionReference {
            repository_variables: inputs.repository_variables,
            repository_secrets: inputs.repository_secrets,
        })?
        .with_rule(ContextAvailability)?
        .with_rule(ExpressionCall)?
        .with_rule(ExpressionType)?
        .with_rule(ObjectRenderedAsText)?
        .with_rule(CollectionComparison)?
        .with_rule(IfCondition)?
        .with_rule(InsertedMapping)?
        .with_rule(JobId)?
        .with_rule(StepId)?
        .with_rule(StepLocalEnvReference)?
        .with_rule(JobNeedsCheck)?
        .with_rule(WorkflowEntryJob)?
        .with_rule(Glob)?
        .with_rule(SnapshotVersionPattern)?
        .with_rule(Matrix)?
        .with_rule(NumericValues)?
        .with_rule(ContainerImage)?
        .with_rule(ContainerCredentials)?
        .with_rule(ContainerRunner)?
        .with_rule(RunnerLabel {
            repository_runner_labels: inputs.repository_runner_labels,
        })?
        .with_rule(ConcurrencyGroup)?
        .with_rule(Events)?
        .with_rule(WorkflowCallInterfaceCheck)?
        .with_rule(WorkflowDispatchInputCheck)?
        .with_rule(ReusableWorkflowPath)?
        .with_rule(Permissions)?
        .with_rule(DeprecatedCommands)?
        .with_rule(EmptyRun)?
        .with_rule(EnvironmentVariableNames)?
        .with_rule(EmptyJob)?
        .with_rule(EmptyTriggers)?
        .with_rule(EmptyDefaults)?
        .with_rule(CacheWriteUntrusted)?
        .with_rule(CacheOperation)?
        .with_rule(ActionBrandingCheck)?
        .with_rule(ActionInputDeprecation)?
        .with_rule(ActionInputId)?
        .with_rule(ActionOutputId)?
        .with_rule(CompositeActionOutputValue)?
        .with_rule(ActionRuntime)?
        .with_rule(ActionLifecycleCondition)?
        .with_rule(MisspelledActionMetadataKey)?
        .with_rule(ParallelSteps)?
        .with_rule(VendorLockIn)?
        .with_rule(UsesReferenceCheck)?
        .with_rule(UnreadableLocalFile)?
        .with_rule(ContainerActionRunner)?
        .with_rule(LocalActionPreHook)?
        .with_rule(MissingLocalAction)?
        .with_rule(MissingFile)?
        .with_rule(ScriptInjection)?
        .with_rule(ScriptInterpolation)?
        .with_rule(MissingPermissions)?
        .with_rule(DuplicateWorkflowName)?
        .with_rule(WorkflowRunNames)?
        .with_rule(SymbolicLinkWorkflow)?
        .with_rule(JobTimeout {
            limits: inputs.job_timeout_limits,
        })?
        .with_rule(StepNameTruncatedInJobLog)?
        .with_rule(CacheCallUnrestricted)?
        .with_rule(DeprecatedInput)?
        .with_rule(ContainerActionOverridePrecedence)?
        .with_rule(SwappedStartsWithEndsWithArguments)?
        .with_rule(JoinLiteral)?
        .with_rule(UnsoundTernary)?
        .with_rule(UncancellableCondition)?
        .with_rule(Coercion)?
        .with_rule(StringConditions)?
        .with_rule(CaseInsensitiveConditions)?
        .with_rule(MixedTypeComparisons)?
        .with_rule(MixedTypeMatrixFilters)
}

pub const SHELLCHECK_RULE_ID: &str = "shellcheck";

pub const WORKFLOW_COMMAND_SYNTAX_RULE_ID: &str = "workflow-command-syntax";

pub const ERREXIT_STATUS_RULE_ID: &str = "errexit-status";
#[cfg(feature = "shellcheck")]
fn with_shellcheck(rules: RuleSet) -> Result<RuleSet, InvalidRuleDeclaration> {
    rules
        .with_rule(ShellCheckScripts::new())?
        .with_rule(InvalidOutputFile)?
        .with_rule(WorkflowCommandSyntax)?
        .with_rule(ErrexitStatus)
}

#[cfg(not(feature = "shellcheck"))]
fn with_shellcheck(rules: RuleSet) -> Result<RuleSet, InvalidRuleDeclaration> {
    Ok(rules)
}

/// The Go implementation ships these rules disabled.
///
/// - `unpinned-reference`: [`rules.md`, line 1272][unpinned-reference-disabled]
/// - `job-timeout`: [`rules.md`, line 681][job-timeout-disabled]
/// - `step-name-truncated-in-job-log`: [`rules.md`, line 1146][step-name-truncated-disabled]
/// - `join-literal`: [`rules.md`, line 691][join-literal-disabled]
/// - `uncancellable-condition`: [`rules.md`, line 1232][uncancellable-condition-disabled]
/// - `case-insensitive-conditions`: [`rules.md`, line 76][case-insensitive-conditions-disabled]
/// - `coercion`: [`rules.md`, line 85][coercion-disabled]
/// - `mixed-type-comparisons`: [`rules.md`, line 782][mixed-type-comparisons-disabled]
/// - `mixed-type-matrix-filters`: [`rules.md`, line 791][mixed-type-matrix-filters-disabled]
/// - `string-conditions`: [`rules.md`, line 1177][string-conditions-disabled]
/// - `workflow-command-syntax`: [`rules.md`, line 1318][workflow-command-syntax-disabled]
/// - `errexit-status`: [`rules.md`, line 386][errexit-status-disabled]
///
/// [unpinned-reference-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1272
/// [job-timeout-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L681
/// [step-name-truncated-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1146
/// [join-literal-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L691
/// [uncancellable-condition-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1232
/// [case-insensitive-conditions-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L76
/// [coercion-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L85
/// [mixed-type-comparisons-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L782
/// [mixed-type-matrix-filters-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L791
/// [string-conditions-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1177
/// [workflow-command-syntax-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1318
/// [errexit-status-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L386
pub fn builtin_rule_enablement() -> Result<RuleEnablement, InvalidIdentifier> {
    [
        UnpinnedReference::METADATA.id,
        JobTimeout::METADATA.id,
        StepNameTruncatedInJobLog::METADATA.id,
        JoinLiteral::METADATA.id,
        UncancellableCondition::METADATA.id,
        CaseInsensitiveConditions::METADATA.id,
        Coercion::METADATA.id,
        MixedTypeComparisons::METADATA.id,
        MixedTypeMatrixFilters::METADATA.id,
        StringConditions::METADATA.id,
        WORKFLOW_COMMAND_SYNTAX_RULE_ID,
        ERREXIT_STATUS_RULE_ID,
    ]
    .into_iter()
    .try_fold(RuleEnablement::every_rule_enabled(), |enablement, rule| {
        Ok(enablement.with_state(RuleId::new(rule)?, RuleState::Disabled))
    })
}
