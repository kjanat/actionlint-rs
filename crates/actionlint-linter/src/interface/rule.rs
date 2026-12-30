use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::ReportedText;
use actionlint_diagnostics::Severity;

use crate::interface::context::RuleContext;
use crate::interface::reporter::Reporter;
use crate::interface::subject::Subject;
use crate::interface::subject::SubjectView;

/// How GitHub handles a finding when the same code can describe an error or an ignored field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GithubReading {
    /// GitHub rejects the text. The finding is an error.
    Rejected(GithubRejection),
    /// GitHub accepts the text and ignores it. The finding is a warning, and an editor fades the
    /// text.
    AcceptedAndIgnored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct RuleCode {
    pub name: &'static str,
    pub default_severity: Severity,
    pub reported_text: Option<ReportedText>,
    pub github_rejection: Option<GithubRejection>,
    pub severity_on_the_calling_line: Option<Severity>,
    pub default_state: RuleDefaultState,
}

impl RuleCode {
    /// A code whose text GitHub accepts.
    pub const fn new(name: &'static str, default_severity: Severity) -> Self {
        Self {
            name,
            default_severity,
            reported_text: None,
            github_rejection: None,
            severity_on_the_calling_line: None,
            default_state: RuleDefaultState::EnabledByDefault,
        }
    }

    /// The file cannot load, even if a condition would skip the offending step.
    pub const fn load_error(name: &'static str) -> Self {
        Self::new(name, Severity::Error).github_rejects(GithubRejection::Load)
    }

    /// The failure occurs when the workflow service or runner evaluates the reported field.
    pub const fn evaluation_error(name: &'static str) -> Self {
        Self::new(name, Severity::Error).github_rejects(GithubRejection::Evaluation)
    }

    /// The rule reports this code only when the configuration enables the code or every rule.
    pub const fn disabled_by_default(self) -> Self {
        Self {
            default_state: RuleDefaultState::DisabledByDefault,
            ..self
        }
    }

    /// GitHub rejects the text under a finding of this code.
    pub const fn github_rejects(self, rejection: GithubRejection) -> Self {
        Self {
            github_rejection: Some(rejection),
            ..self
        }
    }

    /// A finding of this code in an action or a reusable workflow of another repository is reported
    /// with this severity on each `uses:` line that calls it. A code that GitHub rejects needs no
    /// such severity: its finding is reported there with its own.
    pub const fn with_calling_line_severity(self, severity: Severity) -> Self {
        Self {
            severity_on_the_calling_line: Some(severity),
            ..self
        }
    }

    /// A finding of this code points at text that GitHub or the linter ignores, or that nothing
    /// uses.
    pub const fn reporting_text_without_effect(self) -> Self {
        Self {
            reported_text: Some(ReportedText::WithoutEffect),
            ..self
        }
    }

    /// A finding of this code points at text that uses a deprecated feature.
    pub const fn reporting_deprecated_text(self) -> Self {
        Self {
            reported_text: Some(ReportedText::Deprecated),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RuleCodeFamily {
    pub prefix: &'static str,
}

impl RuleCodeFamily {
    pub fn contains(&self, code: &str) -> bool {
        code_belongs_to_family(self.prefix, code)
    }
}

pub(crate) fn code_belongs_to_family(prefix: &str, code: &str) -> bool {
    let Some(rest) = code.strip_prefix(prefix) else {
        return false;
    };
    let digits = rest.trim_start_matches(|character: char| character.is_ascii_uppercase());
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn code_family_prefix_is_valid(prefix: &str) -> bool {
    prefix.bytes().all(|byte| byte.is_ascii_uppercase())
}

pub(crate) fn code_family_pattern(prefix: &str) -> String {
    format!("{prefix}<letters><digits>")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleDefaultState {
    EnabledByDefault,
    DisabledByDefault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct RuleMetadata {
    pub id: &'static str,
    pub description: &'static str,
    pub codes: &'static [&'static RuleCode],
    pub code_families: &'static [&'static RuleCodeFamily],
    pub default_state: RuleDefaultState,
    pub reads_other_rules_load_rejections: bool,
}

impl RuleMetadata {
    pub const fn new(
        id: &'static str,
        description: &'static str,
        codes: &'static [&'static RuleCode],
    ) -> Self {
        Self {
            id,
            description,
            codes,
            code_families: &[],
            default_state: RuleDefaultState::EnabledByDefault,
            reads_other_rules_load_rejections: false,
        }
    }

    pub const fn reading_other_rules_load_rejections(self) -> Self {
        Self {
            reads_other_rules_load_rejections: true,
            ..self
        }
    }

    pub const fn disabled_by_default(self) -> Self {
        Self {
            default_state: RuleDefaultState::DisabledByDefault,
            ..self
        }
    }

    pub const fn with_code_families(
        self,
        code_families: &'static [&'static RuleCodeFamily],
    ) -> Self {
        Self {
            code_families,
            ..self
        }
    }
}

pub trait Rule {
    type Subject: Subject;

    const METADATA: RuleMetadata;

    fn check<'project>(
        &self,
        subject: &SubjectView<'project, Self::Subject>,
        context: &RuleContext<'project, Self::Subject>,
        report: &mut Reporter,
    );
}
