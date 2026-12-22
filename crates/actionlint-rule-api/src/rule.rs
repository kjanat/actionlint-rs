use actionlint_diagnostic::Severity;

use crate::context::RuleContext;
use crate::reporter::Reporter;
use crate::subject::{Subject, SubjectView};

/// What a finding of a code does to a run on GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GithubRunEffect {
    /// GitHub rejects the workflow file at load, or the run fails at startup before any job.
    RunFailsAtLoadOrStartup,
    /// The step or job fails when the run reaches it.
    StepOrJobFailsWhenReached,
    /// The step that uses an action fails while the runner loads the action manifest, whatever
    /// the condition of the inner step that holds the problem.
    StepFailsWhenTheRunnerLoadsTheAction,
    /// The job fails while the runner sets it up, before its first step, whatever the condition
    /// of the step that holds the problem.
    JobFailsWhileTheRunnerSetsItUp,
    /// The run succeeds, and the step or job does nothing.
    RunSucceedsWhileTheStepOrJobDoesNothing,
    NoEffectOnTheRun,
}

impl GithubRunEffect {
    pub fn fails_the_run(self) -> bool {
        match self {
            Self::RunFailsAtLoadOrStartup
            | Self::StepOrJobFailsWhenReached
            | Self::StepFailsWhenTheRunnerLoadsTheAction
            | Self::JobFailsWhileTheRunnerSetsItUp => true,
            Self::RunSucceedsWhileTheStepOrJobDoesNothing | Self::NoEffectOnTheRun => false,
        }
    }
}

/// What the text under a finding of a code is to the reader of the finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReportedText {
    /// GitHub or the linter ignores the text, or nothing uses it. An editor fades it.
    WithoutEffect,
    /// The text uses a deprecated feature. An editor strikes it through.
    Deprecated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct RuleCode {
    pub name: &'static str,
    pub default_severity: Severity,
    pub reported_text: Option<ReportedText>,
    pub effect_on_github_run: GithubRunEffect,
}

impl RuleCode {
    pub const fn new(
        name: &'static str,
        default_severity: Severity,
        effect_on_github_run: GithubRunEffect,
    ) -> Self {
        Self {
            name,
            default_severity,
            effect_on_github_run,
            reported_text: None,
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
    pub effect_on_github_run: GithubRunEffect,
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
    DisabledUntilTheConfigurationEnablesIt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct RuleMetadata {
    pub id: &'static str,
    pub description: &'static str,
    pub codes: &'static [&'static RuleCode],
    pub code_families: &'static [&'static RuleCodeFamily],
    pub default_state: RuleDefaultState,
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
        }
    }

    pub const fn disabled_until_the_configuration_enables_it(self) -> Self {
        Self {
            default_state: RuleDefaultState::DisabledUntilTheConfigurationEnablesIt,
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
