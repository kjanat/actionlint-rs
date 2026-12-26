use std::fmt;

use actionlint_builtin_rules::TimeoutMinutes;
use actionlint_glob_matching::FilterPatternProblems;
use actionlint_glob_matching::RunnerLabelPatternProblem;
use actionlint_project_model::step_shells::InvalidScriptLanguage;
use actionlint_source_text::Span;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;

/// Unknown keys in these legacy sections warn.
///
/// - [`config.md`, lines 59 and 60][legacy-section-warnings]
///
/// [legacy-section-warnings]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L59-L60
const LEGACY_SECTIONS_WITH_WARNED_KEYS: &[&str] = &["self-hosted-runner", "paths"];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingPath(Vec<SettingPathSegment>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingPathSegment {
    Key(String),
    Index(usize),
}

impl SettingPath {
    pub fn root() -> Self {
        Self::default()
    }

    pub fn key(&self, key: &str) -> Self {
        let mut segments = self.0.clone();
        segments.push(SettingPathSegment::Key(key.to_owned()));
        Self(segments)
    }

    pub fn index(&self, index: usize) -> Self {
        let mut segments = self.0.clone();
        segments.push(SettingPathSegment::Index(index));
        Self(segments)
    }

    pub fn segments(&self) -> &[SettingPathSegment] {
        &self.0
    }

    pub fn is_top_level(&self) -> bool {
        self.0.len() == 1
    }

    fn is_inside_legacy_section(&self) -> bool {
        matches!(
            self.0.first(),
            Some(SettingPathSegment::Key(key)) if LEGACY_SECTIONS_WITH_WARNED_KEYS.contains(&key.as_str())
        )
    }
}

impl fmt::Display for SettingPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (position, segment) in self.0.iter().enumerate() {
            match segment {
                SettingPathSegment::Key(key) => {
                    if position > 0 {
                        formatter.write_str(".")?;
                    }
                    formatter.write_str(key)?;
                }
                SettingPathSegment::Index(index) => write!(formatter, "[{index}]")?,
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpectedValue {
    Mapping,
    List,
    Text,
    Boolean,
    TextOrMapping,
    TextOrNull,
    Number,
    RuleLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnsupportedSettingReason {
    NotImplemented,
    RegistryPluginsNotImplemented,
    RuleGroupsNotImplemented,
    RuleOptionsNotImplemented,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocalActionDirectoryDefect {
    MissingPrefix,
    NotLiteral,
    EscapesRepository,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigurationProblemKind {
    InvalidYamlSyntax(YamlSyntaxProblemKind),
    InvalidJsonSyntax {
        detail: String,
    },
    InvalidTomlSyntax {
        detail: String,
    },
    MoreThanOneYamlDocument,
    UnresolvableYamlAlias {
        name: String,
    },
    TruncatedYamlTree,
    YamlAliasExpansionBudgetExceeded,
    KeyIsNotText {
        found: &'static str,
    },
    DuplicateKey {
        key: String,
    },
    UnknownKey {
        path: SettingPath,
    },
    UnsupportedSetting {
        path: SettingPath,
        reason: UnsupportedSettingReason,
    },
    UnexpectedValueType {
        path: SettingPath,
        expected: ExpectedValue,
        found: &'static str,
    },
    UnknownChoice {
        path: SettingPath,
        value: String,
        choices: &'static [&'static str],
    },
    MissingRequiredKey {
        path: SettingPath,
        key: &'static str,
    },
    EmptyText {
        path: SettingPath,
    },
    EmptyList {
        path: SettingPath,
    },
    InvalidFilePattern {
        path: SettingPath,
        pattern: String,
        problems: FilterPatternProblems,
    },
    IgnoreWithoutLocationSelector {
        path: SettingPath,
    },
    InvalidDuration {
        path: SettingPath,
        text: String,
    },
    UnknownRule {
        path: SettingPath,
        name: String,
        closest: Option<String>,
    },
    UnknownRuleCode {
        path: SettingPath,
        rule: String,
        code: String,
    },
    CodeSettingOfADisabledRule {
        path: SettingPath,
        rule: String,
        code: String,
    },
    InvalidRunnerLabelPattern {
        path: SettingPath,
        pattern: String,
        problem: RunnerLabelPatternProblem,
    },
    InvalidLocalActionDirectory {
        path: SettingPath,
        directory: String,
        defect: LocalActionDirectoryDefect,
    },
    DuplicateLocalActionDirectory {
        path: SettingPath,
        directory: String,
    },
    InvalidTimeoutMinutes {
        path: SettingPath,
        text: String,
    },
    InvalidPositiveWholeNumber {
        path: SettingPath,
        text: String,
    },
    InvalidServerVersion {
        path: SettingPath,
        text: String,
    },
    InvalidDayCount {
        path: SettingPath,
        text: String,
    },
    DuplicateLifecyclePolicy {
        path: SettingPath,
        id: String,
    },
    NotExactlyOneKey {
        path: SettingPath,
        keys: &'static [&'static str],
    },
    TimeoutMinimumAboveMaximum {
        path: SettingPath,
        minimum: TimeoutMinutes,
        maximum: TimeoutMinutes,
    },
    InvalidScriptLanguage {
        path: SettingPath,
        language: String,
        problem: InvalidScriptLanguage,
    },
    ShellOptionsOfLanguageWithoutOptions {
        path: SettingPath,
        language: String,
    },
    UnknownShellOption {
        path: SettingPath,
        language: String,
        option: String,
        closest: Option<String>,
    },
    DuplicateShellCommand {
        path: SettingPath,
        command: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigurationProblem {
    pub span: Span,
    pub kind: ConfigurationProblemKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ConfigurationProblemSeverity {
    UnsupportedSetting,
    Warning,
    Error,
}

impl ConfigurationProblemKind {
    /// An unknown top-level key warns and a nested unknown key fails.
    ///
    /// - [`config.md`, lines 58 and 59][unknown-key-severity]
    ///
    /// [unknown-key-severity]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L58-L59
    pub fn severity(&self) -> ConfigurationProblemSeverity {
        match self {
            Self::UnsupportedSetting { .. } => ConfigurationProblemSeverity::UnsupportedSetting,
            Self::UnknownKey { path } if path.is_top_level() || path.is_inside_legacy_section() => {
                ConfigurationProblemSeverity::Warning
            }
            Self::UnknownRule { .. }
            | Self::UnknownRuleCode { .. }
            | Self::CodeSettingOfADisabledRule { .. } => ConfigurationProblemSeverity::Warning,
            Self::InvalidYamlSyntax(_)
            | Self::InvalidJsonSyntax { .. }
            | Self::InvalidTomlSyntax { .. }
            | Self::MoreThanOneYamlDocument
            | Self::UnresolvableYamlAlias { .. }
            | Self::TruncatedYamlTree
            | Self::YamlAliasExpansionBudgetExceeded
            | Self::KeyIsNotText { .. }
            | Self::DuplicateKey { .. }
            | Self::UnknownKey { .. }
            | Self::UnexpectedValueType { .. }
            | Self::UnknownChoice { .. }
            | Self::MissingRequiredKey { .. }
            | Self::EmptyText { .. }
            | Self::EmptyList { .. }
            | Self::InvalidFilePattern { .. }
            | Self::IgnoreWithoutLocationSelector { .. }
            | Self::InvalidDuration { .. }
            | Self::InvalidRunnerLabelPattern { .. }
            | Self::InvalidLocalActionDirectory { .. }
            | Self::DuplicateLocalActionDirectory { .. }
            | Self::InvalidTimeoutMinutes { .. }
            | Self::InvalidPositiveWholeNumber { .. }
            | Self::InvalidServerVersion { .. }
            | Self::InvalidDayCount { .. }
            | Self::DuplicateLifecyclePolicy { .. }
            | Self::NotExactlyOneKey { .. }
            | Self::TimeoutMinimumAboveMaximum { .. }
            | Self::InvalidScriptLanguage { .. }
            | Self::ShellOptionsOfLanguageWithoutOptions { .. }
            | Self::UnknownShellOption { .. }
            | Self::DuplicateShellCommand { .. } => ConfigurationProblemSeverity::Error,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidYamlSyntax(_)
            | Self::InvalidJsonSyntax { .. }
            | Self::InvalidTomlSyntax { .. }
            | Self::MoreThanOneYamlDocument
            | Self::UnresolvableYamlAlias { .. }
            | Self::TruncatedYamlTree
            | Self::YamlAliasExpansionBudgetExceeded
            | Self::KeyIsNotText { .. }
            | Self::DuplicateKey { .. } => "invalid-configuration-syntax",
            Self::UnknownKey { .. } => "unknown-configuration-key",
            Self::UnsupportedSetting { .. } => "unsupported-configuration-setting",
            Self::UnexpectedValueType { .. }
            | Self::UnknownChoice { .. }
            | Self::MissingRequiredKey { .. }
            | Self::EmptyText { .. }
            | Self::EmptyList { .. }
            | Self::InvalidFilePattern { .. }
            | Self::IgnoreWithoutLocationSelector { .. }
            | Self::InvalidDuration { .. }
            | Self::InvalidRunnerLabelPattern { .. }
            | Self::InvalidLocalActionDirectory { .. }
            | Self::DuplicateLocalActionDirectory { .. }
            | Self::InvalidTimeoutMinutes { .. }
            | Self::InvalidPositiveWholeNumber { .. }
            | Self::InvalidServerVersion { .. }
            | Self::InvalidDayCount { .. }
            | Self::DuplicateLifecyclePolicy { .. }
            | Self::NotExactlyOneKey { .. }
            | Self::TimeoutMinimumAboveMaximum { .. }
            | Self::InvalidScriptLanguage { .. }
            | Self::ShellOptionsOfLanguageWithoutOptions { .. }
            | Self::UnknownShellOption { .. }
            | Self::DuplicateShellCommand { .. } => "invalid-configuration-value",
            Self::UnknownRule { .. } | Self::UnknownRuleCode { .. } => "unknown-configured-rule",
            Self::CodeSettingOfADisabledRule { .. } => "code-setting-of-a-disabled-rule",
        }
    }
}
