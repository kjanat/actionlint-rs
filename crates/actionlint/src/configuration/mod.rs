pub mod editing;
mod file;
mod file_location;
mod lint_settings_resolution;
mod problem_wording;
mod problems;
mod runner_snapshot;
mod strict_json;
mod tree;

pub use crate::configuration::file::{
    ConfigurationFile, DeclaredLifecyclePolicies, EnforcedLifecyclePolicyLayer,
    FORBIDDEN_SUPPRESSION_REPORT_NAMES, FileSelection, ForbiddenSuppressionOptions,
    ForbiddenSuppressionReport, IgnoreDeclaration, LocalActionSource, LocalPluginDeclaration,
    NO_PLUGIN_OPTIONS, NetworkSettings, ParsedConfigurationFile,
    ParsedEnforcedLifecyclePolicyLayer, RULE_LEVEL_NAMES, RULE_PRESET_NAMES, RepositorySettings,
    RuleLevel, RuleOptions, RulePreset, RuleSettingDeclaration, ShellDeclaration, Spanned,
    duration_text, parse_configuration_file, parse_duration, parse_enforced_lifecycle_policy_layer,
};
pub use crate::configuration::file_location::{
    CONFIGURATION_DIRECTORY, CONFIGURATION_FILE_CANDIDATES, ConfigurationFormat,
    default_configuration_file_path,
};
pub use crate::configuration::lint_settings_resolution::{
    ResolvedLintSettings, resolve_lint_settings,
};
pub use crate::configuration::problem_wording::configuration_problem_wording;
pub(crate) use crate::configuration::problem_wording::runner_snapshot_problem_statement;
pub use crate::configuration::problems::{
    ConfigurationProblem, ConfigurationProblemKind, ConfigurationProblemSeverity, ExpectedValue,
    LocalActionDirectoryDefect, SettingPath, SettingPathSegment, UnsupportedSettingReason,
};
pub use crate::configuration::runner_snapshot::{
    RunnerSnapshotPart, RunnerSnapshotProblem, RunnerSupportPolicyDefect, parse_runner_snapshot,
};
pub use crate::configuration::strict_json::{JsonKind, JsonShapeProblem};
pub use crate::configuration::tree::{
    ConfigurationMappingEntry, ConfigurationNode, ConfigurationNodeValue, ParsedConfigurationTree,
    parse_configuration_tree,
};
