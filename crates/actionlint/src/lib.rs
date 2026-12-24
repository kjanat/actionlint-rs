mod check;
mod configuration_messages;
mod configured_check;
mod enforced_lifecycle_policies;
mod in_memory_check;
mod rule_listing;
#[cfg(test)]
mod rule_listing_tests;

pub use crate::check::{
    CheckError, CheckPlugins, CheckVerdict, CheckedProject, ConfiguredPlugin, PluginFailure,
    PluginSupport, builtin_rule_enablement, check_paths, check_paths_with_plugins, check_verdict,
};
#[cfg(not(target_arch = "wasm32"))]
pub use crate::check::{
    CompiledComponentStorage, GitHubRemoteFiles, PluginLimits, PluginRuntime, github_remote_files,
    github_remote_files_with_policy, load_plugins,
};
pub use crate::in_memory_check::{
    InMemoryCheckError, InMemoryFile, InMemoryFilePathProblem, check_in_memory_files,
    check_in_memory_files_assessed_on,
};
pub use crate::rule_listing::{
    RuleCodeDetail, RuleCodeFamilyListing, RuleCodeListing, RuleListing, RuleListingError,
    RulesListing, builtin_rule_listings, render_rule_listing, render_rules_listing,
    rule_explanation, rule_listings_of, rule_listings_with_plugin_rules, severity_name,
};
pub use actionlint_builtin_rules as builtin_rules;
pub use actionlint_builtin_rules::builtin_rule_set;
pub use actionlint_configuration as configuration;
pub use actionlint_configuration_editing as configuration_editing;
pub use actionlint_diagnostic as diagnostic;
pub use actionlint_fix_application as fix_application;
pub use actionlint_github_runner_compatibility::{
    CalendarDate, WorkflowService, WorkflowServiceProblem,
};
pub use actionlint_project_model as project_model;
pub use actionlint_report_rendering as report_rendering;
pub use actionlint_rule_api as rule_api;
pub use actionlint_shell_command_analysis as shell_command_analysis;
pub use actionlint_source_text as source_text;
pub use actionlint_suppression_policy::{
    REMOTE_FINDING_VISIBILITY_NAMES, RemoteFindingVisibility, RuleEnablement, RuleState,
    SUPPRESSION_POLICY_RULE_CODES, evaluation_point_of, go_rule_correspondence,
    go_rule_ids_selecting,
};

pub use crate::configuration_messages::configuration_problem_wording;
pub use crate::configured_check::{
    CONFIGURATION_VARIABLE, CheckEnvironment, CommandLineSettings, ConfigurationChoice,
    ConfigurationLoadError, EffectiveSettings, LoadedConfiguration, RunnerHostInputs,
    RunnerProviderChoice, RunnerTarget, SettingOrigin, SettingValue, check_configuration_file,
    check_paths_with_configuration, check_paths_with_configuration_until_cancelled,
    configuration_choice_with_variable, effective_settings, load_configuration,
    project_root_of_the_working_directory, resolved_lint_settings,
};
#[cfg(not(target_arch = "wasm32"))]
pub use crate::enforced_lifecycle_policies::{
    AcquiredPolicyDocuments, PolicyNetworkAccess, acquire_enforced_lifecycle_policies,
};
pub use crate::enforced_lifecycle_policies::{
    DownloadedPolicyDocuments, EnforcedLifecyclePolicyError, EnforcedLifecyclePolicyProblem,
};
pub use actionlint_analysis_cancellation::{
    AnalysisCancellation, AnalysisCancellationRequester, AnalysisCancelled,
};
pub use actionlint_analysis_engine::{AnalysisReport, analyze, unavailability_reason};
pub use actionlint_host_interfaces::{
    CommitId, CommittedFileLocation, FileSystem, GitRepository, HttpClient, HttpFailure,
    HttpGetRequest, HttpResponse, HttpResponseBody, InMemoryFileSystem,
    InMemoryRemoteRepositoryFiles, RemoteFileContent, RemoteFileLocation, RemoteRepositoryFiles,
    RemoteRetrievalFailure, RemoteRevision, RevisionResolution,
};
#[cfg(not(target_arch = "wasm32"))]
pub use actionlint_host_interfaces::{GitCommandLine, NativeFileSystem, NativeHttpClient};
#[cfg(not(target_arch = "wasm32"))]
pub use actionlint_plugin_host::{
    PluginCallFailure, PluginFailureCause, PluginLoadError, PluginProtocolViolation,
    UncheckedScriptReason,
};
pub use actionlint_plugin_registry::{PluginReference, PluginResolutionError};
pub use actionlint_project_model::RepositoryFileScope;
pub use actionlint_reference_resolution::{
    DEFAULT_NAMED_REFERENCE_FRESHNESS, NamedReferenceFreshness, NetworkAccess,
    RemoteFileCachePolicy, default_cache_directory,
};
pub use actionlint_report_rendering::{
    JsonIncompletenessNote, JsonReport, ProjectAnalysis, TerminalColors, json_report,
    render_check_summary, render_json_report, render_pretty_report,
};
