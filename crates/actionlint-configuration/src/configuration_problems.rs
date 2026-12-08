use std::fmt;

use actionlint_glob_matching::FilterPatternProblems;
use actionlint_source_text::Span;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;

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
    RuleLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnsupportedSettingReason {
    NotImplemented,
    RegistryPluginsNotImplemented,
    RuleGroupsNotImplemented,
    RuleOptionsNotImplemented,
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
    // An unknown top-level key warns and a nested unknown key fails, following upstream/actionlint docs/config.md:58.
    pub fn severity(&self) -> ConfigurationProblemSeverity {
        match self {
            Self::UnsupportedSetting { .. } => ConfigurationProblemSeverity::UnsupportedSetting,
            Self::UnknownKey { path } if path.is_top_level() => {
                ConfigurationProblemSeverity::Warning
            }
            Self::UnknownRule { .. } | Self::UnknownRuleCode { .. } => {
                ConfigurationProblemSeverity::Warning
            }
            Self::InvalidYamlSyntax(_)
            | Self::InvalidJsonSyntax { .. }
            | Self::InvalidTomlSyntax { .. }
            | Self::MoreThanOneYamlDocument
            | Self::UnresolvableYamlAlias { .. }
            | Self::TruncatedYamlTree
            | Self::KeyIsNotText { .. }
            | Self::DuplicateKey { .. }
            | Self::UnknownKey { .. }
            | Self::UnexpectedValueType { .. }
            | Self::UnknownChoice { .. }
            | Self::MissingRequiredKey { .. }
            | Self::EmptyText { .. }
            | Self::InvalidFilePattern { .. }
            | Self::IgnoreWithoutLocationSelector { .. }
            | Self::InvalidDuration { .. } => ConfigurationProblemSeverity::Error,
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
            | Self::KeyIsNotText { .. }
            | Self::DuplicateKey { .. } => "invalid-configuration-syntax",
            Self::UnknownKey { .. } => "unknown-configuration-key",
            Self::UnsupportedSetting { .. } => "unsupported-configuration-setting",
            Self::UnexpectedValueType { .. }
            | Self::UnknownChoice { .. }
            | Self::MissingRequiredKey { .. }
            | Self::EmptyText { .. }
            | Self::InvalidFilePattern { .. }
            | Self::IgnoreWithoutLocationSelector { .. }
            | Self::InvalidDuration { .. } => "invalid-configuration-value",
            Self::UnknownRule { .. } | Self::UnknownRuleCode { .. } => "unknown-configured-rule",
        }
    }
}
