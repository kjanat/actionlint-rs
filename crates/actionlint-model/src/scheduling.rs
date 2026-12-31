use crate::*;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::time::Duration;

/// One expansion of a job. Another matrix row, event or caller gets its own scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobInstanceId {
    pub job: JobId,
    pub scenario: ScenarioId,
}

/// A rerun preserves the expansion but has a new attempt number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobRunId {
    pub instance: JobInstanceId,
    pub attempt: NonZeroU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScenarioId(Id<Self>);

/// A distinct identity is allocated when constructing a fresh scenario.
/// The token cannot be copied into an independent expansion.
#[derive(Debug)]
pub struct Expansion(ScenarioId);
impl Default for Expansion {
    fn default() -> Self {
        Self(ScenarioId(Id::fresh()))
    }
}

/// The event which initiated a run can cross workflow call boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Push,
    PullRequest,
    PullRequestTarget,
    MergeGroup,
    WorkflowRun,
    ImageVersion,
    Simple(SimpleEvent),
    Activity(ActivityEvent),
    RepositoryDispatch,
    Schedule,
    WorkflowDispatch,
}

impl EventKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Push => "push",
            Self::PullRequest => "pull_request",
            Self::PullRequestTarget => "pull_request_target",
            Self::MergeGroup => "merge_group",
            Self::WorkflowRun => "workflow_run",
            Self::ImageVersion => "image_version",
            Self::RepositoryDispatch => "repository_dispatch",
            Self::Schedule => "schedule",
            Self::WorkflowDispatch => "workflow_dispatch",
            Self::Simple(event) => match event {
                SimpleEvent::Create => "create",
                SimpleEvent::Delete => "delete",
                SimpleEvent::Deployment => "deployment",
                SimpleEvent::DeploymentStatus => "deployment_status",
                SimpleEvent::Fork => "fork",
                SimpleEvent::Gollum => "gollum",
                SimpleEvent::PageBuild => "page_build",
                SimpleEvent::Public => "public",
                SimpleEvent::Status => "status",
            },
            Self::Activity(event) => match event {
                ActivityEvent::BranchProtectionRule => "branch_protection_rule",
                ActivityEvent::CheckRun => "check_run",
                ActivityEvent::CheckSuite => "check_suite",
                ActivityEvent::Discussion => "discussion",
                ActivityEvent::DiscussionComment => "discussion_comment",
                ActivityEvent::IssueComment => "issue_comment",
                ActivityEvent::Issues => "issues",
                ActivityEvent::Label => "label",
                ActivityEvent::Milestone => "milestone",
                ActivityEvent::Project => "project",
                ActivityEvent::ProjectCard => "project_card",
                ActivityEvent::ProjectColumn => "project_column",
                ActivityEvent::PullRequestComment => "pull_request_comment",
                ActivityEvent::PullRequestReview => "pull_request_review",
                ActivityEvent::PullRequestReviewComment => "pull_request_review_comment",
                ActivityEvent::RegistryPackage => "registry_package",
                ActivityEvent::Release => "release",
                ActivityEvent::Watch => "watch",
            },
        }
    }
}

#[derive(Debug)]
pub enum GitRef<'a> {
    Branch(&'a str),
    Tag(&'a str),
    PullRequestMerge(u64),
    Other(&'a str),
}

#[derive(Debug)]
pub enum ContributionSource<'a> {
    SameRepository,
    Fork(&'a Repository),
}

/// An observed or possible event. The payload is supplied by the caller.
/// A reusable workflow invocation receives the same event as its caller.
/// The initiating event. The call chain records how a reusable workflow received that event.
#[derive(Debug)]
pub struct Event<'a> {
    pub kind: EventKind,
    pub activity: Option<Activity>,
    pub payload: BTreeMap<String, Value>,
    pub actor: Option<&'a str>,
    pub repository: Option<&'a Repository>,
    pub source: Option<ContributionSource<'a>>,
    pub git_ref: Option<GitRef<'a>>,
    pub commit: Option<&'a Commit>,
}

impl Event<'_> {
    pub fn new(kind: EventKind) -> Self {
        Self {
            kind,
            activity: None,
            payload: BTreeMap::new(),
            actor: None,
            repository: None,
            source: None,
            git_ref: None,
            commit: None,
        }
    }
}

/// A workflow can fail during startup before any job reaches a worker.
/// The result of a running workflow can differ from any one job's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkflowRunState {
    #[default]
    Unobserved,
    FailedAtStartup,
    Running,
    Finished(Status),
}

/// A fact about scheduling. A cancelled queued job need never acquire a runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JobState {
    #[default]
    Expanded,
    Queued(QueueReason),
    Scheduled,
    /// The service failed the job before it could run, for example on a missing runner group.
    FailedBeforeStart,
    Running,
    Skipped,
    CancelledInQueue(Cancellation),
    Cancelled(Cancellation),
    Finished(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueReason {
    Needs(JobId),
    Approval,
    Runner,
    Concurrency,
    MatrixLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cancellation {
    Requested,
    Superseded,
    FailFast(JobRunId),
    Timeout,
}

/// Effective limits can differ from the requested values on the declaration.
#[derive(Debug, Default)]
pub struct JobLimits {
    pub timeout: Option<Duration>,
    pub cancellation_grace: Option<Duration>,
    pub concurrency_group: Option<String>,
    pub background_slots: Option<NonZeroU32>,
}

/// One correlated expansion supplied by the caller. A queued or skipped job
/// is inspectable even when there is no operation to run on a worker.
#[derive(Debug, Clone, Copy)]
pub struct JobInstance<'a> {
    pub(crate) workflow: &'a Workflow,
    pub(crate) job: &'a Job,
    pub(crate) scenario: &'a Scenario<'a>,
}

impl Workflow {
    pub fn instance<'a>(
        &'a self,
        id: JobId,
        scenario: &'a Scenario<'a>,
    ) -> Option<JobInstance<'a>> {
        let job = self.job_by_key(id)?;
        if let Some(caller) = scenario.caller
            && caller.target()?.key() != self.key()
        {
            return None;
        }
        Some(JobInstance {
            workflow: self,
            job,
            scenario,
        })
    }

    /// Rows stay paired with the supplied runner, event, inputs and restrictions.
    pub fn instances<'a>(
        &'a self,
        id: JobId,
        rows: &'a [Scenario<'a>],
    ) -> impl Iterator<Item = JobInstance<'a>> {
        rows.iter().filter_map(move |row| self.instance(id, row))
    }
}

impl<'a> JobInstance<'a> {
    pub fn id(self) -> JobInstanceId {
        JobInstanceId {
            job: self.job.key(),
            scenario: self.scenario.id(),
        }
    }
    pub fn run_id(self) -> JobRunId {
        JobRunId {
            instance: self.id(),
            attempt: self.attempt().number,
        }
    }
    pub fn workflow(self) -> &'a Workflow {
        self.workflow
    }
    pub fn job(self) -> &'a Job {
        self.job
    }
    pub fn scenario(self) -> &'a Scenario<'a> {
        self.scenario
    }
    pub fn attempt(self) -> &'a Attempt {
        self.scenario.attempt(self.job.key())
    }
    pub fn state(self) -> JobState {
        if self.attempt().state == JobState::Expanded
            && self
                .job
                .condition
                .as_ref()
                .is_some_and(|c| self.scenario.condition(c) == Match::No)
        {
            return JobState::Skipped;
        }
        self.attempt().state
    }
    /// A startup failure can affect every job in a workflow or just this attempt.
    pub fn startup_failed(self) -> bool {
        self.scenario.run_state == WorkflowRunState::FailedAtStartup
            || self.attempt().state == JobState::FailedBeforeStart
    }

    /// Whether this job could have started, given the supplied run and job observations.
    pub fn can_start(self) -> bool {
        !self.startup_failed()
            && !matches!(
                self.state(),
                JobState::Skipped
                    | JobState::CancelledInQueue(_)
                    | JobState::Finished(Outcome {
                        outcome: Status::Skipped,
                        ..
                    })
            )
    }

    /// The output declarations of this attempt's selected workflow or step job.
    /// Computed keys and insertions remain candidates for any name.
    pub fn output_candidates(self, name: &str) -> Vec<&'a Located<Entry>> {
        match &self.job.kind {
            JobKind::Steps(body) => candidates(&body.outputs, name),
            JobKind::Call { .. } => self
                .workflow_resolution()
                .and_then(Resolution::target)
                .and_then(Workflow::contract)
                .and_then(|c| output_binding(&c.outputs, name))
                .into_iter()
                .collect(),
        }
    }

    /// Only a step job can expose an execution on a worker. For a partially
    /// specified expansion this describes a possible run, including future steps.
    pub fn execution(self, facts: &'a Facts) -> Option<Execution<'a>> {
        if !self.can_start() {
            return None;
        }
        let JobKind::Steps(body) = &self.job.kind else {
            return None;
        };
        Some(Execution::new(self, body, facts))
    }
}

/// Observations for one attempt of a job expansion. [Scenario::retry] replaces these
/// observations while preserving the job declaration.
#[derive(Debug)]
pub struct Attempt {
    pub evaluations: Evaluations,
    pub deployment: Option<DeploymentRecord>,
    pub containers: Containers,
    /// Resolutions supplied for these particular workspace snapshots.
    /// Action keys refer to the main phase and cover its lifecycle hooks.
    pub actions: BTreeMap<OperationId, Resolution<Action>>,
    pub workflow: Option<Resolution<Workflow>>,
    pub credentials: Credentials,
    /// Job outputs withheld or sent by the runner, keyed by their declaration.
    pub exports: BTreeMap<BindingId, Export>,
    /// A selected supplier for a matrix output read, when known.
    pub suppliers: BTreeMap<ReferenceId, JobRunId>,
    pub runtime: Vec<RuntimeVariable>,
    number: NonZeroU32,
    pub state: JobState,
    pub limits: JobLimits,
    /// One aggregate dependency result per need in this scenario.
    pub dependencies: BTreeMap<JobId, Status>,
    /// Step observations may differ between calls of one shared composite.
    pub outcomes: BTreeMap<OperationId, Outcome>,
    pub timeouts: BTreeMap<OperationId, Duration>,
    /// Observations while a background producer remains unsynchronized.
    pub observations: BTreeMap<(OperationId, OperationId), Progress>,
    /// The resolved targets of a computed wait or cancel, in evaluation order.
    pub targets: BTreeMap<OperationId, Vec<String>>,
    pub conditions: BTreeMap<(OperationId, ExpressionId), bool>,
    pub(crate) command_observations: BTreeMap<OperationId, Vec<CommandObservation>>,
}
impl Default for Attempt {
    fn default() -> Self {
        Self {
            deployment: None,
            containers: Containers::default(),
            evaluations: Evaluations::default(),
            actions: BTreeMap::new(),
            exports: BTreeMap::new(),
            suppliers: BTreeMap::new(),
            workflow: None,
            credentials: Credentials::default(),
            runtime: vec![],
            number: NonZeroU32::MIN,
            state: JobState::Expanded,
            limits: JobLimits::default(),
            dependencies: BTreeMap::new(),
            outcomes: BTreeMap::new(),
            timeouts: BTreeMap::new(),
            observations: BTreeMap::new(),
            targets: BTreeMap::new(),
            conditions: BTreeMap::new(),
            command_observations: BTreeMap::new(),
        }
    }
}

impl Scenario<'_> {
    pub fn id(&self) -> ScenarioId {
        self.expansion.0
    }
}

/// Attempt data belongs to one job in one correlated scenario. Retrying
/// discards every previous observation for that job, including resolved targets.
#[derive(Debug, Default)]
pub struct Attempts(BTreeMap<JobId, Attempt>);

impl Scenario<'_> {
    pub fn attempt(&self, job: JobId) -> &Attempt {
        static INITIAL: std::sync::LazyLock<Attempt> = std::sync::LazyLock::new(Attempt::default);
        self.attempts.0.get(&job).unwrap_or(&INITIAL)
    }
    pub fn attempt_mut(&mut self, job: JobId) -> &mut Attempt {
        self.attempts.0.entry(job).or_default()
    }
    pub fn retry(&mut self, job: JobId) -> Option<NonZeroU32> {
        let number = self.attempt(job).number.checked_add(1)?;
        self.attempts.0.insert(
            job,
            Attempt {
                number,
                ..Default::default()
            },
        );
        Some(number)
    }
}
