use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::InvalidIdentifier;
use actionlint_diagnostics::ReportedText;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;

use crate::rule_interface::RuleCode;
use crate::rule_interface::RuleDefaultState;
use crate::rule_interface::RuleMetadata;
use crate::rule_interface::code_belongs_to_family;
use crate::rule_interface::code_family_pattern;
use crate::rule_interface::code_family_prefix_is_valid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidRuleDeclaration {
    InvalidRuleId(InvalidIdentifier),
    InvalidCode(InvalidIdentifier),
    DuplicateRuleId(RuleId),
    DuplicateCode {
        rule: RuleId,
        code: DiagnosticCode,
    },
    InvalidCodeFamilyPrefix {
        rule: RuleId,
        prefix: String,
    },
    OverlappingCodeFamilies {
        rule: RuleId,
        shorter_prefix: String,
        longer_prefix: String,
    },
    FixedCodeInCodeFamily {
        rule: RuleId,
        code: DiagnosticCode,
        prefix: String,
    },
}

impl fmt::Display for InvalidRuleDeclaration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRuleId(error) | Self::InvalidCode(error) => error.fmt(formatter),
            Self::DuplicateRuleId(rule) => write!(formatter, "rule {rule} is declared twice"),
            Self::DuplicateCode { rule, code } => {
                write!(formatter, "rule {rule} declares code {code} twice")
            }
            Self::InvalidCodeFamilyPrefix { rule, prefix } => write!(
                formatter,
                "rule {rule} declares the code family prefix \"{prefix}\", which holds a character other than A to Z"
            ),
            Self::OverlappingCodeFamilies {
                rule,
                shorter_prefix,
                longer_prefix,
            } => write!(
                formatter,
                "rule {rule} declares the code families {} and {}, and a code can belong to both",
                code_family_pattern(shorter_prefix),
                code_family_pattern(longer_prefix)
            ),
            Self::FixedCodeInCodeFamily { rule, code, prefix } => write!(
                formatter,
                "rule {rule} declares code {code}, which also belongs to its code family {}",
                code_family_pattern(prefix)
            ),
        }
    }
}

impl Error for InvalidRuleDeclaration {}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeclaredCode {
    pub code: DiagnosticCode,
    pub default_severity: Severity,
    pub reported_text: Option<ReportedText>,
    pub github_rejection: Option<GithubRejection>,
    pub severity_on_the_calling_line: Option<Severity>,
    pub default_state: RuleDefaultState,
}

impl DeclaredCode {
    pub fn new(code: DiagnosticCode, default_severity: Severity) -> Self {
        Self {
            code,
            default_severity,
            reported_text: None,
            github_rejection: None,
            severity_on_the_calling_line: None,
            default_state: RuleDefaultState::EnabledByDefault,
        }
    }

    pub fn declaring(code: &RuleCode) -> Result<Self, InvalidIdentifier> {
        Ok(Self {
            code: DiagnosticCode::new(code.name)?,
            default_severity: code.default_severity,
            reported_text: code.reported_text,
            github_rejection: code.github_rejection,
            severity_on_the_calling_line: code.severity_on_the_calling_line,
            default_state: code.default_state,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredCodeFamily {
    pub prefix: String,
}

impl DeclaredCodeFamily {
    pub fn contains(&self, code: &str) -> bool {
        code_belongs_to_family(&self.prefix, code)
    }

    pub fn pattern(&self) -> String {
        code_family_pattern(&self.prefix)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeDeclaration<'declaration> {
    Fixed(&'declaration DeclaredCode),
    InFamily {
        family: &'declaration DeclaredCodeFamily,
        code: DiagnosticCode,
    },
}

impl CodeDeclaration<'_> {
    pub fn code(&self) -> &DiagnosticCode {
        match self {
            Self::Fixed(declared) => &declared.code,
            Self::InFamily { code, .. } => code,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDeclaration {
    id: RuleId,
    description: String,
    subject: &'static str,
    codes: Vec<DeclaredCode>,
    code_families: Vec<DeclaredCodeFamily>,
    script_languages: Vec<String>,
    default_state: RuleDefaultState,
}

impl RuleDeclaration {
    pub fn new(
        id: RuleId,
        description: impl Into<String>,
        subject: &'static str,
        codes: Vec<DeclaredCode>,
        code_families: Vec<DeclaredCodeFamily>,
    ) -> Result<Self, InvalidRuleDeclaration> {
        let mut seen_codes = BTreeSet::new();
        for declared in &codes {
            if !seen_codes.insert(&declared.code) {
                return Err(InvalidRuleDeclaration::DuplicateCode {
                    rule: id,
                    code: declared.code.clone(),
                });
            }
        }
        for (index, family) in code_families.iter().enumerate() {
            if !code_family_prefix_is_valid(&family.prefix) {
                return Err(InvalidRuleDeclaration::InvalidCodeFamilyPrefix {
                    rule: id,
                    prefix: family.prefix.clone(),
                });
            }
            for earlier in code_families.iter().take(index) {
                let (shorter, longer) = if earlier.prefix.len() <= family.prefix.len() {
                    (earlier, family)
                } else {
                    (family, earlier)
                };
                if longer.prefix.starts_with(&shorter.prefix) {
                    return Err(InvalidRuleDeclaration::OverlappingCodeFamilies {
                        rule: id,
                        shorter_prefix: shorter.prefix.clone(),
                        longer_prefix: longer.prefix.clone(),
                    });
                }
            }
            if let Some(declared) = codes
                .iter()
                .find(|declared| family.contains(declared.code.as_str()))
            {
                return Err(InvalidRuleDeclaration::FixedCodeInCodeFamily {
                    rule: id,
                    code: declared.code.clone(),
                    prefix: family.prefix.clone(),
                });
            }
        }
        Ok(Self {
            id,
            description: description.into(),
            subject,
            codes,
            code_families,
            script_languages: Vec::new(),
            default_state: RuleDefaultState::EnabledByDefault,
        })
    }

    pub fn reading_script_languages(self, script_languages: Vec<String>) -> Self {
        Self {
            script_languages,
            ..self
        }
    }

    pub fn disabled_until_the_configuration_enables_it(self) -> Self {
        Self {
            default_state: RuleDefaultState::DisabledUntilTheConfigurationEnablesIt,
            ..self
        }
    }

    pub(crate) fn from_metadata(
        metadata: &RuleMetadata,
        subject: &'static str,
    ) -> Result<Self, InvalidRuleDeclaration> {
        let id = RuleId::new(metadata.id).map_err(InvalidRuleDeclaration::InvalidRuleId)?;
        let codes = metadata
            .codes
            .iter()
            .map(|code| DeclaredCode::declaring(code).map_err(InvalidRuleDeclaration::InvalidCode))
            .collect::<Result<Vec<_>, _>>()?;
        let code_families = metadata
            .code_families
            .iter()
            .map(|family| DeclaredCodeFamily {
                prefix: family.prefix.to_owned(),
            })
            .collect();
        let declaration = Self::new(id, metadata.description, subject, codes, code_families)?;
        Ok(match metadata.default_state {
            RuleDefaultState::EnabledByDefault => declaration,
            RuleDefaultState::DisabledUntilTheConfigurationEnablesIt => {
                declaration.disabled_until_the_configuration_enables_it()
            }
        })
    }

    pub fn id(&self) -> &RuleId {
        &self.id
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn subject(&self) -> &'static str {
        self.subject
    }

    pub fn codes(&self) -> &[DeclaredCode] {
        &self.codes
    }

    pub fn code_families(&self) -> &[DeclaredCodeFamily] {
        &self.code_families
    }

    pub fn script_languages(&self) -> &[String] {
        &self.script_languages
    }

    pub fn default_state(&self) -> RuleDefaultState {
        self.default_state
    }

    pub fn code_declaration(&self, name: &str) -> Option<CodeDeclaration<'_>> {
        if let Some(declared) = self
            .codes
            .iter()
            .find(|declared| declared.code.as_str() == name)
        {
            return Some(CodeDeclaration::Fixed(declared));
        }
        let family = self
            .code_families
            .iter()
            .find(|family| family.contains(name))?;
        let code = DiagnosticCode::new(name).ok()?;
        Some(CodeDeclaration::InFamily { family, code })
    }
}
