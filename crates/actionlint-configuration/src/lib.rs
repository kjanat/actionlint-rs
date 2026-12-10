mod configuration_file;
mod configuration_file_location;
mod configuration_problems;
mod configuration_tree;
mod lint_settings_resolution;

pub use crate::configuration_file::{
    ConfigurationFile, FORBIDDEN_SUPPRESSION_REPORT_NAMES, FileSelection,
    ForbiddenSuppressionOptions, ForbiddenSuppressionReport, IgnoreDeclaration, LocalActionSource,
    LocalPluginDeclaration, NO_PLUGIN_OPTIONS, NetworkSettings, ParsedConfigurationFile,
    RULE_LEVEL_NAMES, RULE_PRESET_NAMES, RepositorySettings, RuleLevel, RuleOptions, RulePreset,
    RuleSettingDeclaration, ShellDeclaration, Spanned, duration_text, parse_configuration_file,
    parse_duration,
};
pub use crate::configuration_file_location::{
    CONFIGURATION_DIRECTORY, CONFIGURATION_FILE_CANDIDATES, ConfigurationFormat,
    default_configuration_file_path,
};
pub use crate::configuration_problems::{
    ConfigurationProblem, ConfigurationProblemKind, ConfigurationProblemSeverity, ExpectedValue,
    LocalActionDirectoryDefect, SettingPath, SettingPathSegment, UnsupportedSettingReason,
};
pub use crate::configuration_tree::{
    ConfigurationMappingEntry, ConfigurationNode, ConfigurationNodeValue, ParsedConfigurationTree,
    parse_configuration_tree,
};
pub use crate::lint_settings_resolution::{
    ResolvedLintSettings, SUPPRESSION_POLICY_RULES, resolve_lint_settings,
};
