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
pub use crate::check::{CompiledComponentStorage, PluginLimits, PluginRuntime, load_plugins};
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
pub use actionlint_project_model as project_model;
pub use actionlint_project_model::runner_inventory_and_support_lifecycle::{
    CalendarDate, WorkflowService, WorkflowServiceProblem,
};
pub use actionlint_report_rendering as report_rendering;
pub use actionlint_rule_analysis::finding_completion::{
    REMOTE_FINDING_VISIBILITY_NAMES, RemoteFindingVisibility, evaluation_point_of,
};
pub use actionlint_rule_analysis::rule_enablement::{RuleEnablement, RuleState};
pub use actionlint_rule_analysis::suppression::SUPPRESSION_POLICY_RULE_CODES;
pub use actionlint_source_text as source_text;

pub use crate::configuration_messages::configuration_problem_wording;
pub use crate::configured_check::{
    CONFIGURATION_VARIABLE, CheckEnvironment, CommandLineSettings, ConfigurationChoice,
    ConfigurationLoadError, EffectiveSettings, LoadedConfiguration, RunnerHostInputs,
    RunnerProviderChoice, RunnerTarget, SettingOrigin, SettingValue, check_configuration_file,
    check_paths_with_configuration, check_paths_with_configuration_until_cancelled,
    configuration_choice_with_variable, effective_settings, load_configuration,
    project_root_of_the_working_directory, resolved_lint_settings,
};
pub use crate::enforced_lifecycle_policies::{
    AcquiredPolicyDocuments, CachedDocument, DownloadedDocumentCache,
    DownloadedDocumentCacheFailure, DownloadedPolicyDocuments, EnforcedLifecyclePolicyError,
    EnforcedLifecyclePolicyProblem, PolicyNetworkAccess, acquire_enforced_lifecycle_policies,
};
#[cfg(not(target_arch = "wasm32"))]
pub use actionlint_plugin_host::{
    PluginCallFailure, PluginFailureCause, PluginLoadError, PluginProtocolViolation,
    UncheckedScriptReason,
};
pub use actionlint_plugin_registry::{PluginReference, PluginResolutionError};
pub use actionlint_project_model::RepositoryFileScope;
pub use actionlint_project_model::cancellation::{
    AnalysisCancellation, AnalysisCancellationRequester, AnalysisCancelled,
};
pub use actionlint_project_model::host_ports::{
    CommitId, CommittedFileLocation, DEFAULT_NAMED_REFERENCE_FRESHNESS, FileSystem, GitRepository,
    HttpClient, HttpFailure, HttpGetRequest, HttpResponse, HttpResponseBody,
    NamedReferenceFreshness, NetworkAccess, RemoteFileCachePolicy, RemoteFileContent,
    RemoteFileLocation, RemoteRepositoryFiles, RemoteRetrievalFailure, RemoteRevision,
    RevisionResolution,
};
pub use actionlint_project_model::hosts_without_effects::{
    InMemoryFileSystem, InMemoryRemoteRepositoryFiles,
};
pub use actionlint_report_rendering::{
    JsonIncompletenessNote, JsonReport, ProjectAnalysis, TerminalColors, json_report,
    render_check_summary, render_json_report, render_pretty_report,
};
pub use actionlint_rule_analysis::analysis_report::AnalysisReport;
pub use actionlint_rule_analysis::project_analysis::{analyze, unavailability_reason};
