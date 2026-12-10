use actionlint_diagnostic::Severity;

use crate::context::RuleContext;
use crate::reporter::Reporter;
use crate::subject::{Subject, SubjectView};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PinnedSourceLine {
    pub repository: &'static str,
    pub commit: &'static str,
    pub file: &'static str,
    pub line: u32,
}

impl PinnedSourceLine {
    pub fn permalink(&self) -> String {
        format!(
            "https://github.com/{}/blob/{}/{}#L{}",
            self.repository, self.commit, self.file, self.line
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GithubProbePush {
    pub repository: &'static str,
    pub commit: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GithubProbeOutcome {
    WorkflowFileRejectedAtLoad,
    RunFailedAtStartup,
    RunFailedBeforeAnyJobRan,
    JobFailedBeforeItsSteps,
    StepFailed,
    RunCancelledWhileItsJobWaitedForARunner,
    WorkflowRan,
}

impl GithubProbeOutcome {
    pub fn description(self) -> &'static str {
        match self {
            Self::WorkflowFileRejectedAtLoad => "GitHub rejected the workflow file at load",
            Self::RunFailedAtStartup => "the run failed at startup",
            Self::RunFailedBeforeAnyJobRan => "the run failed before any job ran",
            Self::JobFailedBeforeItsSteps => "the job failed before its steps ran",
            Self::StepFailed => "the step failed",
            Self::RunCancelledWhileItsJobWaitedForARunner => {
                "the run was cancelled while its job waited for a runner"
            }
            Self::WorkflowRan => "the workflow ran",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GithubProbeMeasurement {
    pub push: GithubProbePush,
    pub workflow_file: &'static str,
    pub run: u64,
    pub outcome: GithubProbeOutcome,
    pub github_message: Option<&'static str>,
}

impl GithubProbeMeasurement {
    pub fn file_permalink(&self) -> String {
        format!(
            "https://github.com/{}/blob/{}/{}",
            self.push.repository, self.push.commit, self.workflow_file
        )
    }

    pub fn run_link(&self) -> String {
        format!(
            "https://github.com/{}/actions/runs/{}",
            self.push.repository, self.run
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunEffectEvidence {
    MeasuredOnGithub {
        measurements: &'static [GithubProbeMeasurement],
    },
    ActionsRunnerSource(PinnedSourceLine),
    Schema(PinnedSourceLine),
    GoImplementation(PinnedSourceLine),
    DeclaredByPlugin,
}

impl RunEffectEvidence {
    pub fn is_measured_on_github(self) -> bool {
        match self {
            Self::MeasuredOnGithub { .. } => true,
            Self::ActionsRunnerSource(_)
            | Self::Schema(_)
            | Self::GoImplementation(_)
            | Self::DeclaredByPlugin => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GithubRunEffect {
    RunFailsAtLoadOrStartup(RunEffectEvidence),
    StepOrJobFailsWhenReached(RunEffectEvidence),
    RunSucceedsWhileTheStepOrJobDoesNothing(RunEffectEvidence),
    NoEffectOnTheRun,
}

impl GithubRunEffect {
    pub fn fails_the_run(self) -> bool {
        match self {
            Self::RunFailsAtLoadOrStartup(_) | Self::StepOrJobFailsWhenReached(_) => true,
            Self::RunSucceedsWhileTheStepOrJobDoesNothing(_) | Self::NoEffectOnTheRun => false,
        }
    }

    pub fn evidence(self) -> Option<RunEffectEvidence> {
        match self {
            Self::RunFailsAtLoadOrStartup(evidence)
            | Self::StepOrJobFailsWhenReached(evidence)
            | Self::RunSucceedsWhileTheStepOrJobDoesNothing(evidence) => Some(evidence),
            Self::NoEffectOnTheRun => None,
        }
    }

    pub fn fails_the_run_as_measured_on_github(self) -> bool {
        self.fails_the_run()
            && self
                .evidence()
                .is_some_and(RunEffectEvidence::is_measured_on_github)
    }
}

/// A property of the text a finding points at, which an editor shows on that text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReportedTextTag {
    /// GitHub or the linter ignores the text, or nothing uses it.
    UnusedOrIgnored,
    /// The text uses a deprecated feature.
    Deprecated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RuleCode {
    pub name: &'static str,
    pub default_severity: Severity,
    pub reported_text_tags: &'static [ReportedTextTag],
    pub effect_on_github_run: GithubRunEffect,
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
pub struct RuleMetadata {
    pub id: &'static str,
    pub description: &'static str,
    pub codes: &'static [&'static RuleCode],
    pub code_families: &'static [&'static RuleCodeFamily],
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
