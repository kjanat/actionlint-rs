mod action_branding;
mod action_identifiers;
mod action_input_deprecation;
mod action_lifecycle_condition;
mod action_replaceable_by_runner_tool;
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
mod events;
mod excessive_macos_runner_usage;
mod executable_bit;
mod expression_call;
mod expression_reference;
mod expression_rule_support;
mod expression_syntax;
mod expression_type;
mod glob;
#[cfg(test)]
mod glob_tests;
pub mod go_rule_names;
mod identifier_validation;
mod if_condition;
mod inserted_mapping;
mod invalid_output_file;
mod job_id;
mod job_needs;
mod job_timeout;
mod join_literal;
mod lifecycle_report;
mod local_action_pre_hook;
mod mapping_position_names;
mod matrix;
mod missing_file;
mod missing_local_action;
mod missing_permissions;
mod misspelled_action_metadata_key;
mod mixed_type_comparisons;
mod mixed_type_matrix_filters;
mod needs_of_a_job_fix;
mod node_release_schedule;
mod numeric_values;
mod object_rendered_as_text;
mod parallel_steps;
mod permission_levels;
mod permissions;
#[cfg(test)]
mod readings_of_each_occurrence;
mod repository_name_references;
mod required_input;
mod reusable_workflow_path;
mod run_script_reading_or_unevaluated_place;
mod run_script_source_span;
pub mod runner_file_records;
mod runner_label;
mod runner_support;
mod runtime_lifecycle;
mod script_injection;
mod script_interpolation;
mod script_shell;
mod script_value_outcomes;
mod shell_name;
mod snapshot_version_pattern;
mod source_text_edits;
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
mod token_permissions_a_job_needs;
mod trigger_trust;
mod uncancellable_condition;
mod unknown_input;
mod unpinned_reference;
mod unpinned_reference_inside_called_file;
mod unreadable_local_file;
mod unsound_ternary;
mod untrusted_action_input;
mod uses_reference;
mod vendor_lock_in;
mod workflow_call;
mod workflow_call_interface;
pub mod workflow_command_lines;
mod workflow_command_syntax;
mod workflow_dispatch_input;
mod workflow_entry_job;
mod workflow_run_names;
mod workspace_relative_uses;
mod yaml_syntax_codes;
mod yaml_syntax_problem_wording;
#[cfg(test)]
mod yaml_syntax_problem_wording_tests;

use actionlint_diagnostic::DiagnosticWording;
use actionlint_glob_matching::FilterPatternProblemKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleRuleLevel;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowService;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_rule_analysis::rule_declarations::InvalidRuleDeclaration;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;

pub use crate::action_branding::ActionBrandingCheck;
pub use crate::action_branding::UNKNOWN_BRANDING_COLOR;
pub use crate::action_branding::UNKNOWN_BRANDING_ICON;
pub use crate::action_identifiers::ActionInputId;
pub use crate::action_identifiers::ActionOutputId;
pub use crate::action_identifiers::INVALID_ACTION_INPUT_ID;
pub use crate::action_identifiers::INVALID_ACTION_OUTPUT_ID;
pub use crate::action_input_deprecation::ActionInputDeprecation;
pub use crate::action_input_deprecation::EMPTY_DEPRECATION_MESSAGE;
pub use crate::action_lifecycle_condition::ActionLifecycleCondition;
pub use crate::action_lifecycle_condition::POST_IF_WITHOUT_POST;
pub use crate::action_lifecycle_condition::PRE_IF_WITHOUT_PRE;
pub use crate::action_replaceable_by_runner_tool::ActionReplaceableByRunnerTool;
pub use crate::action_replaceable_by_runner_tool::RUNNER_TOOL_DOES_THE_SAME;
pub use crate::action_runtime::ActionRuntime;
pub use crate::action_runtime::RUNTIME_REPLACED_BY_NODE24;
pub use crate::cache_call_unrestricted::CacheCallUnrestricted;
pub use crate::cache_call_unrestricted::REUSABLE_WORKFLOW_CALL_WITHOUT_CACHE_MODE;
pub use crate::cache_operation::CACHE_OPERATION_BLOCKED_BY_CACHE_MODE;
pub use crate::cache_operation::CacheOperation;
pub use crate::cache_write_untrusted::CACHE_WRITES_ON_LOW_TRUST_TRIGGER;
pub use crate::cache_write_untrusted::CacheWriteUntrusted;
pub use crate::case_insensitive_conditions::CASE_INSENSITIVE_IDENTITY_COMPARISON;
pub use crate::case_insensitive_conditions::CaseInsensitiveConditions;
pub use crate::coercion::ARGUMENT_CONVERTED_TO_STRING;
pub use crate::coercion::COMPARISON_RELIES_ON_COERCION;
pub use crate::coercion::Coercion;
pub use crate::collection_comparison::COLLECTION_IDENTITY_COMPARISON;
pub use crate::collection_comparison::CollectionComparison;
pub use crate::composite_action_output_value::COMPOSITE_OUTPUT_WITHOUT_VALUE;
pub use crate::composite_action_output_value::CompositeActionOutputValue;
pub use crate::concurrency_group::CONCURRENCY_GROUP_TOO_LONG;
pub use crate::concurrency_group::ConcurrencyGroup;
pub use crate::concurrency_group::MISSING_CONCURRENCY_GROUP;
pub use crate::concurrency_group::QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS;
pub use crate::container_action_override_precedence::ContainerActionOverridePrecedence;
pub use crate::container_action_override_precedence::MANIFEST_COMMAND_OVERRIDES_INPUT;
pub use crate::container_action_runner::CONTAINER_ACTION_ON_RUNNER_WITHOUT_DOCKER_DAEMON;
pub use crate::container_action_runner::CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX;
pub use crate::container_action_runner::ContainerActionRunner;
pub use crate::container_credentials::ContainerCredentials;
pub use crate::container_credentials::HARDCODED_CONTAINER_PASSWORD;
pub use crate::container_credentials::INCOMPLETE_REGISTRY_CREDENTIALS;
pub use crate::container_image::CONTAINER_WITHOUT_IMAGE;
pub use crate::container_image::ContainerImage;
pub use crate::container_image::EMPTY_IMAGE_AFTER_DOCKER_PREFIX;
pub use crate::container_runner::CONTAINER_ON_RUNNER_WITHOUT_DOCKER_DAEMON;
pub use crate::container_runner::CONTAINER_ON_RUNNER_WITHOUT_LINUX;
pub use crate::container_runner::ContainerRunner;
pub use crate::context_availability::CONTEXT_NOT_AVAILABLE;
pub use crate::context_availability::ContextAvailability;
pub use crate::context_availability::FUNCTION_NOT_AVAILABLE;
pub use crate::cron_schedule::CronSchedule;
pub use crate::cron_schedule::INVALID_CRON_EXPRESSION;
pub use crate::cron_schedule::SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES;
pub use crate::cron_schedule::UNKNOWN_TIME_ZONE;
pub use crate::deprecated_commands::DEPRECATED_WORKFLOW_COMMAND;
pub use crate::deprecated_commands::DeprecatedCommands;
pub use crate::deprecated_input::DEPRECATED_INPUT_SUPPLIED;
pub use crate::deprecated_input::DeprecatedInput;
pub use crate::duplicate_workflow_name::DuplicateWorkflowName;
pub use crate::duplicate_workflow_name::WORKFLOW_NAME_USED_TWICE;
pub use crate::empty_defaults::DEFAULTS_WITHOUT_SETTING;
pub use crate::empty_defaults::EmptyDefaults;
pub use crate::empty_job::EmptyJob;
pub use crate::empty_job::JOB_WITHOUT_STEPS;
pub use crate::empty_run::EMPTY_RUN_SCRIPT;
pub use crate::empty_run::EmptyRun;
pub use crate::empty_triggers::EmptyTriggers;
pub use crate::empty_triggers::WORKFLOW_WITHOUT_TRIGGERS;
pub use crate::environment_variable_names::EnvironmentVariableNames;
pub use crate::environment_variable_names::INVALID_ENVIRONMENT_VARIABLE_NAME;
pub use crate::environment_variable_names::invalid_environment_variable_name_wording;
pub use crate::events::ACTIVITY_TYPE_NOT_OF_EVENT;
pub use crate::events::EMPTY_WORKFLOWS_FILTER;
pub use crate::events::Events;
pub use crate::events::FILTER_NOT_OF_EVENT;
pub use crate::events::FILTER_WITH_ITS_IGNORE_FILTER;
pub use crate::events::SCHEDULE_WITHOUT_ENTRIES;
pub use crate::events::TOO_MANY_WORKFLOW_DISPATCH_INPUTS;
pub use crate::events::WORKFLOW_RUN_WITHOUT_WORKFLOWS;
pub use crate::excessive_macos_runner_usage::ExcessiveMacOsRunnerUsage;
pub use crate::excessive_macos_runner_usage::MATRIX_ABOVE_MACOS_JOB_LIMIT;
pub use crate::excessive_macos_runner_usage::MacOsJobsPerMatrixLimit;
pub use crate::excessive_macos_runner_usage::SUPERSEDED_PULL_REQUEST_RUNS;
pub use crate::executable_bit::ExecutableBit;
pub use crate::executable_bit::SCRIPT_WITHOUT_EXECUTABLE_BIT;
pub use crate::expression_call::ExpressionCall;
pub use crate::expression_call::FORMAT_STRING_DEFECT;
pub use crate::expression_call::FUNCTION_NAME_WITHOUT_CALL;
pub use crate::expression_call::INVALID_JSON_ARGUMENT;
pub use crate::expression_call::JSON_MEMBER_COLLISION;
pub use crate::expression_call::PERMISSIVE_JSON_ARGUMENT;
pub use crate::expression_call::UNREFERENCED_FORMAT_ARGUMENT;
pub use crate::expression_call::WRONG_ARGUMENT_COUNT;
pub use crate::expression_reference::ExpressionReference;
pub use crate::expression_reference::INVALID_CONFIGURATION_VARIABLE_NAME;
pub use crate::expression_reference::UNDOCUMENTED_EVENT_PROPERTY;
pub use crate::expression_reference::UNKNOWN_CONFIGURATION_VARIABLE;
pub use crate::expression_reference::UNKNOWN_CONTEXT;
pub use crate::expression_reference::UNKNOWN_FUNCTION;
pub use crate::expression_reference::UNKNOWN_PROPERTY;
pub use crate::expression_reference::UNKNOWN_SECRET;
pub use crate::expression_syntax::EXPRESSION_EXCEEDS_MAXIMUM_LENGTH;
pub use crate::expression_syntax::ExpressionSyntax;
pub use crate::expression_syntax::INVALID_EXPRESSION_SYNTAX;
pub use crate::expression_type::ARGUMENT_CONTENT_UNUSED;
pub use crate::expression_type::ARGUMENT_TYPE_MISMATCH;
pub use crate::expression_type::ExpressionType;
pub use crate::expression_type::OPERAND_TYPE_MISMATCH;
pub use crate::expression_type::RESULT_TYPE_MISMATCH;
pub use crate::glob::FILTER_PATTERN_THAT_MATCHES_NOTHING;
pub use crate::glob::Glob;
pub use crate::glob::INVALID_FILTER_PATTERN;
pub use crate::glob::NO_INCLUDING_FILTER_PATTERN;
pub use crate::if_condition::CONSTANT_FALSE_CONDITION;
pub use crate::if_condition::CONSTANT_TRUE_CONDITION;
pub use crate::if_condition::IfCondition;
pub use crate::if_condition::TEXT_AROUND_EXPRESSION;
pub use crate::inserted_mapping::EMPTY_KEY_IN_INSERTED_MAPPING;
pub use crate::inserted_mapping::InsertedMapping;
pub use crate::invalid_output_file::DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER;
pub use crate::invalid_output_file::DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER;
pub use crate::invalid_output_file::InvalidOutputFile;
pub use crate::invalid_output_file::LINE_WITHOUT_A_RECORD_FORM;
pub use crate::job_id::INVALID_JOB_ID;
pub use crate::job_id::JobId;
pub use crate::job_id::RESERVED_JOB_ID_PREFIX;
pub use crate::job_needs::JobNeedsCheck;
pub use crate::job_needs::NEEDS_DEPENDENCY_CYCLE;
pub use crate::job_needs::NEEDS_UNKNOWN_JOB;
pub use crate::job_timeout::JOB_WITHOUT_TIMEOUT;
pub use crate::job_timeout::JobTimeout;
pub use crate::job_timeout::JobTimeoutLimits;
pub use crate::job_timeout::TIMEOUT_ABOVE_CONFIGURED_MAXIMUM;
pub use crate::job_timeout::TIMEOUT_BELOW_CONFIGURED_MINIMUM;
pub use crate::job_timeout::TimeoutMinimumAboveMaximum;
pub use crate::job_timeout::TimeoutMinutes;
pub use crate::join_literal::JOIN_OF_STRING_LITERAL;
pub use crate::join_literal::JoinLiteral;
pub use crate::local_action_pre_hook::LocalActionPreHook;
pub use crate::local_action_pre_hook::PRE_HOOK_OF_LOCAL_ACTION_SKIPPED;
pub use crate::matrix::DUPLICATE_MATRIX_VALUE;
pub use crate::matrix::EMPTY_MATRIX_EXCLUDE_ENTRY;
pub use crate::matrix::EMPTY_MATRIX_INCLUDE_ENTRY;
pub use crate::matrix::EMPTY_MATRIX_VECTOR;
pub use crate::matrix::EXCLUDE_MATCHES_NO_COMBINATION;
pub use crate::matrix::MATRIX_WITHOUT_VECTOR;
pub use crate::matrix::Matrix;
pub use crate::matrix::UNKNOWN_MATRIX_EXCLUDE_KEY;
pub use crate::missing_file::EXECUTION_FILE_IS_UNBUILT_OUTPUT;
pub use crate::missing_file::EXECUTION_FILE_MISSING;
pub use crate::missing_file::MissingFile;
pub use crate::missing_local_action::LOCAL_ACTION_BEFORE_CHECKOUT;
pub use crate::missing_local_action::LOCAL_ACTION_NOT_FOUND;
pub use crate::missing_local_action::MissingLocalAction;
pub use crate::missing_permissions::JOB_WITHOUT_PERMISSIONS;
pub use crate::missing_permissions::MissingPermissions;
pub use crate::missing_permissions::PermissionRequirement;
pub use crate::missing_permissions::WORKFLOW_WITHOUT_PERMISSIONS;
pub use crate::misspelled_action_metadata_key::KEY_ONE_EDIT_FROM_DOCUMENTED_KEY;
pub use crate::misspelled_action_metadata_key::MisspelledActionMetadataKey;
pub use crate::mixed_type_comparisons::MixedTypeComparisons;
pub use crate::mixed_type_comparisons::STRING_COMPARED_WITH_NUMBER_OR_BOOLEAN;
pub use crate::mixed_type_matrix_filters::MATRIX_FILTER_COMPARES_DIFFERENT_TYPES;
pub use crate::mixed_type_matrix_filters::MixedTypeMatrixFilters;
pub use crate::numeric_values::MAX_PARALLEL_NOT_POSITIVE;
pub use crate::numeric_values::MAX_PARALLEL_OUT_OF_RANGE;
pub use crate::numeric_values::MAX_PARALLEL_TRUNCATED;
pub use crate::numeric_values::NumericValues;
pub use crate::numeric_values::TRAILING_ZERO_FLOAT;
pub use crate::object_rendered_as_text::OBJECT_OR_ARRAY_IN_TEXT;
pub use crate::object_rendered_as_text::ObjectRenderedAsText;
pub use crate::parallel_steps::BACKGROUND_INSIDE_PARALLEL_GROUP;
pub use crate::parallel_steps::NESTED_PARALLEL_GROUP;
pub use crate::parallel_steps::ParallelSteps;
pub use crate::parallel_steps::REFERENCE_TO_RESERVED_STEP_ID;
pub use crate::parallel_steps::REFERENCE_TO_STEP_NOT_IN_BACKGROUND;
pub use crate::parallel_steps::REFERENCE_TO_UNKNOWN_STEP;
pub use crate::parallel_steps::STEP_REFERENCES_ITSELF;
pub use crate::parallel_steps::WAIT_ALL_SET_TO_FALSE;
pub use crate::parallel_steps::WAIT_OR_CANCEL_INSIDE_PARALLEL_GROUP;
pub use crate::permissions::INVALID_PERMISSION_LEVEL;
pub use crate::permissions::Permissions;
pub use crate::permissions::UNKNOWN_PERMISSION_SCOPE;
pub use crate::repository_name_references::RepositoryNames;
pub use crate::required_input::REQUIRED_INPUT_NOT_SUPPLIED;
pub use crate::required_input::RequiredInput;
pub use crate::reusable_workflow_path::JOB_USES_NAMES_NO_WORKFLOW;
pub use crate::reusable_workflow_path::REUSABLE_WORKFLOW_NOT_A_YAML_FILE;
pub use crate::reusable_workflow_path::REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY;
pub use crate::reusable_workflow_path::ReusableWorkflowPath;
pub use crate::runner_label::CONFLICTING_RUNNER_LABELS;
pub use crate::runner_label::EMPTY_RUNNER_LABEL_LIST;
pub use crate::runner_label::INVALID_RUNNER_GROUP_NAME;
pub use crate::runner_label::NO_RUNNER_MATCHES_INVENTORY;
pub use crate::runner_label::RepositoryRunnerLabels;
pub use crate::runner_label::RunnerLabel;
pub use crate::runner_label::UNKNOWN_RUNNER_LABEL;
pub use crate::runner_support::RUNNER_DEPRECATED;
pub use crate::runner_support::RUNNER_SUPPORT_ENDS;
pub use crate::runner_support::RUNNER_SUPPORT_STARTS;
pub use crate::runner_support::RUNNER_UNSUPPORTED;
pub use crate::runner_support::RunnerSupport;
pub use crate::runtime_lifecycle::RUNTIME_SUPPORT_ENDS;
pub use crate::runtime_lifecycle::RUNTIME_SUPPORT_STARTS;
pub use crate::runtime_lifecycle::RuntimeLifecycle;
pub use crate::script_injection::SECRET_INTERPOLATION;
pub use crate::script_injection::ScriptInjection;
pub use crate::script_injection::UNTRUSTED_INTERPOLATION;
pub use crate::script_interpolation::SCALAR_PASTED_INTO_SCRIPT_TEXT;
pub use crate::script_interpolation::ScriptInterpolation;
pub use crate::script_interpolation::VALUE_MAY_CHANGE_SCRIPT_SYNTAX;
pub use crate::shell_name::SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER;
pub use crate::shell_name::ShellName;
pub use crate::shell_name::UNKNOWN_SHELL_NAME;
pub use crate::snapshot_version_pattern::INVALID_SNAPSHOT_VERSION_PATTERN;
pub use crate::snapshot_version_pattern::SnapshotVersionPattern;
pub use crate::step_id::DUPLICATE_STEP_ID;
pub use crate::step_id::INVALID_STEP_ID;
pub use crate::step_id::RESERVED_STEP_ID_PREFIX;
pub use crate::step_id::StepId;
pub use crate::step_local_env_reference::ENV_DECLARED_ONLY_BY_AN_EARLIER_STEP;
pub use crate::step_local_env_reference::StepLocalEnvReference;
pub use crate::step_name_truncated_in_job_log::STEP_NAME_WIDER_THAN_JOB_LOG_LINE;
pub use crate::step_name_truncated_in_job_log::StepNameTruncatedInJobLog;
pub use crate::string_conditions::BARE_STRING_CONDITION;
pub use crate::string_conditions::StringConditions;
pub use crate::swapped_starts_with_ends_with_arguments::LITERAL_SEARCHED_FOR_COMPUTED_AFFIX;
pub use crate::swapped_starts_with_ends_with_arguments::SwappedStartsWithEndsWithArguments;
pub use crate::symbolic_link_workflow::SymbolicLinkWorkflow;
pub use crate::symbolic_link_workflow::WORKFLOW_FILE_IS_SYMBOLIC_LINK;
pub use crate::syntax_check::SyntaxCheck;
pub use crate::uncancellable_condition::JOB_RUNS_AFTER_CANCELLATION;
pub use crate::uncancellable_condition::UncancellableCondition;
pub use crate::unknown_input::INPUT_NOT_DECLARED_BY_ACTION;
pub use crate::unknown_input::UnknownInput;
pub use crate::unpinned_reference::ACTION_NOT_PINNED_TO_COMMIT;
pub use crate::unpinned_reference::CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST;
pub use crate::unpinned_reference::REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT;
pub use crate::unpinned_reference::UnpinnedReference;
pub use crate::unpinned_reference_inside_called_file::PINNED_CALL_RUNS_UNPINNED_ACTION;
pub use crate::unpinned_reference_inside_called_file::UNPINNED_CALL_RUNS_UNPINNED_ACTION;
pub use crate::unpinned_reference_inside_called_file::UnpinnedReferenceInsideCalledFile;
pub use crate::unreadable_local_file::LOCAL_ACTION_UNREADABLE;
pub use crate::unreadable_local_file::LOCAL_WORKFLOW_UNREADABLE;
pub use crate::unreadable_local_file::UnreadableLocalFile;
pub use crate::unsound_ternary::FALSY_MIDDLE_OPERAND;
pub use crate::unsound_ternary::UnsoundTernary;
pub use crate::untrusted_action_input::UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT;
pub use crate::untrusted_action_input::UntrustedActionInput;
pub use crate::uses_reference::UNRESOLVABLE_REPOSITORY_REFERENCE;
pub use crate::uses_reference::UNRESOLVABLE_REUSABLE_WORKFLOW_REFERENCE;
pub use crate::uses_reference::UsesReferenceCheck;
pub use crate::vendor_lock_in::REPOSITORY_URL_IN_USES;
pub use crate::vendor_lock_in::VendorLockIn;
pub use crate::workflow_call::CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS;
pub use crate::workflow_call::INPUT_NOT_DECLARED_BY_WORKFLOW;
pub use crate::workflow_call::MAXIMUM_NESTED_REUSABLE_WORKFLOW_CALLS;
pub use crate::workflow_call::REQUIRED_SECRET_NOT_SUPPLIED;
pub use crate::workflow_call::REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED;
pub use crate::workflow_call::REUSABLE_WORKFLOW_NESTED_TOO_DEEPLY;
pub use crate::workflow_call::SECRET_NOT_DECLARED_BY_WORKFLOW;
pub use crate::workflow_call::WorkflowCall;
pub use crate::workflow_call_interface::DEFAULT_DOES_NOT_MATCH_INPUT_TYPE;
pub use crate::workflow_call_interface::DEFAULT_OF_REQUIRED_INPUT;
pub use crate::workflow_call_interface::DEFAULT_READS_UNSET_INPUT;
pub use crate::workflow_call_interface::WorkflowCallInterfaceCheck;
pub use crate::workflow_command_syntax::UNKNOWN_WORKFLOW_COMMAND;
pub use crate::workflow_command_syntax::WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR;
pub use crate::workflow_command_syntax::WorkflowCommandSyntax;
pub use crate::workflow_dispatch_input::CHOICE_WITHOUT_OPTIONS;
pub use crate::workflow_dispatch_input::DEFAULT_NOT_AMONG_OPTIONS;
pub use crate::workflow_dispatch_input::DISPATCH_DEFAULT_DOES_NOT_MATCH_INPUT_TYPE;
pub use crate::workflow_dispatch_input::DUPLICATE_CHOICE_OPTION;
pub use crate::workflow_dispatch_input::OPTIONS_WITHOUT_CHOICE_TYPE;
pub use crate::workflow_dispatch_input::WorkflowDispatchInputCheck;
pub use crate::workflow_entry_job::NO_JOB_WITHOUT_NEEDS;
pub use crate::workflow_entry_job::WorkflowEntryJob;
pub use crate::workflow_run_names::WORKFLOW_PATTERN_MATCHES_NO_WORKFLOW;
pub use crate::workflow_run_names::WORKFLOW_PATTERNS_EXCLUDE_EVERY_WORKFLOW;
pub use crate::workflow_run_names::WorkflowRunNames;
pub use crate::workspace_relative_uses::WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT;
pub use crate::workspace_relative_uses::WorkspaceRelativeUses;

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
    pub permission_requirement: PermissionRequirement,
    pub mac_os_jobs_per_matrix_limit: MacOsJobsPerMatrixLimit,
    pub repository_service: WorkflowService,
    pub lifecycle_policies: Vec<LifecyclePolicy>,
    pub enforced_lifecycle_policies: Vec<LifecyclePolicy>,
    pub runner_support_level: LifecycleRuleLevel,
    pub runtime_lifecycle_level: LifecycleRuleLevel,
    pub custom_shells: CustomShells,
}

pub fn builtin_rule_set() -> Result<RuleSet, InvalidRuleDeclaration> {
    builtin_rule_set_with_inputs(BuiltinRuleInputs::default())
}

pub fn builtin_rule_set_with_inputs(
    inputs: BuiltinRuleInputs,
) -> Result<RuleSet, InvalidRuleDeclaration> {
    RuleSet::new()
        .with_rule(SyntaxCheck)?
        .with_rule(UnpinnedReference)?
        .with_rule(UnpinnedReferenceInsideCalledFile)?
        .with_rule(ActionReplaceableByRunnerTool)?
        .with_rule(CronSchedule)?
        .with_rule(ShellName)?
        .with_rule(UnknownInput)?
        .with_rule(UntrustedActionInput)?
        .with_rule(RequiredInput)?
        .with_rule(WorkflowCall)?
        .with_rule(ExecutableBit)?
        .with_rule(InvalidOutputFile {
            custom_shells: inputs.custom_shells.clone(),
        })?
        .with_rule(WorkflowCommandSyntax {
            custom_shells: inputs.custom_shells,
        })?
        .with_rule(ExpressionSyntax)?
        .with_rule(ExpressionReference {
            repository_variables: inputs.repository_variables,
            repository_secrets: inputs.repository_secrets.clone(),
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
        .with_rule(RunnerSupport {
            repository_service: inputs.repository_service.clone(),
            lifecycle_policies: inputs.lifecycle_policies.clone(),
            enforced_lifecycle_policies: inputs.enforced_lifecycle_policies.clone(),
            level: inputs.runner_support_level,
        })?
        .with_rule(RuntimeLifecycle {
            repository_service: inputs.repository_service.clone(),
            lifecycle_policies: inputs.lifecycle_policies.clone(),
            enforced_lifecycle_policies: inputs.enforced_lifecycle_policies.clone(),
            level: inputs.runtime_lifecycle_level,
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
        .with_rule(WorkspaceRelativeUses)?
        .with_rule(MissingFile)?
        .with_rule(ScriptInjection {
            repository_secrets: inputs.repository_secrets,
        })?
        .with_rule(ScriptInterpolation)?
        .with_rule(MissingPermissions {
            requirement: inputs.permission_requirement,
        })?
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
        .with_rule(MixedTypeMatrixFilters)?
        .with_rule(ExcessiveMacOsRunnerUsage {
            limit: inputs.mac_os_jobs_per_matrix_limit,
        })
}
