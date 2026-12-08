mod check;
mod configuration_messages;
mod configured_check;

pub use crate::check::{
    CheckError, CheckPlugins, CheckVerdict, CheckedProject, GitHubRemoteFiles, check_paths,
    check_paths_with_plugins, check_verdict, github_remote_files, github_remote_files_with_policy,
    load_plugins,
};
pub use actionlint_builtin_rules::{builtin_rule_enablement, builtin_rule_set};
pub use actionlint_configuration as configuration;
pub use actionlint_configuration_editing as configuration_editing;
pub use actionlint_diagnostic as diagnostic;
pub use actionlint_fix_application as fix_application;
pub use actionlint_project_model as project_model;
pub use actionlint_report_rendering as report_rendering;
pub use actionlint_rule_api as rule_api;
pub use actionlint_source_text as source_text;
pub use actionlint_suppression_policy::{RuleEnablement, RuleState};

pub use crate::configuration_messages::configuration_problem_message;
pub use crate::configured_check::{
    CheckEnvironment, CommandLineSettings, ConfigurationChoice, ConfigurationLoadError,
    EffectiveSettings, LoadedConfiguration, SettingOrigin, SettingValue,
    check_paths_with_configuration, effective_settings, load_configuration, resolved_lint_settings,
};
pub use actionlint_analysis_engine::{
    AnalysisReport, Coverage, Diagnostic, LintResult, analyze, lint_text,
};
pub use actionlint_host_interfaces::{
    FileSystem, GitCommandLine, GitRepository, InMemoryFileSystem, InMemoryRemoteRepositoryFiles,
    NativeFileSystem, RemoteRepositoryFiles,
};
pub use actionlint_plugin_host::{
    COMPILED_COMPONENT_DIRECTORY, PluginCallFailure, PluginContractViolation, PluginFailure,
    PluginFailureCause, PluginLimits, PluginLoadError,
};
pub use actionlint_plugin_registry::{PluginReference, PluginResolutionError};
pub use actionlint_reference_resolution::{
    DEFAULT_NAMED_REFERENCE_FRESHNESS, NamedReferenceFreshness, NetworkAccess,
    RemoteFileCachePolicy, default_cache_directory,
};
pub use actionlint_report_rendering::{
    JsonReport, ProjectAnalysis, TerminalColors, json_report, render_json_report,
    render_pretty_report, render_summary_line,
};
