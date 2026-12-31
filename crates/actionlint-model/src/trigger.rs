use crate::*;

/// Filter order matters. An included pattern may negate a preceding match.
#[derive(Debug)]
pub enum Filter {
    Include(Vec<Located<Pattern>>),
    Ignore(Vec<Located<String>>),
}
#[derive(Debug)]
pub enum Pattern {
    Match(String),
    Negate(String),
}

#[derive(Debug, Default)]
pub struct Push {
    pub branches: Option<Filter>,
    pub tags: Option<Filter>,
    pub paths: Option<Filter>,
}

#[derive(Debug, Default)]
pub struct PullRequest {
    pub activities: Vec<Located<Activity>>,
    pub branches: Option<Filter>,
    pub paths: Option<Filter>,
}

#[derive(Debug)]
pub struct Schedule {
    pub cron: Located<String>,
    pub timezone: Option<Located<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Activity {
    Answered,
    Assigned,
    AutoMergeDisabled,
    AutoMergeEnabled,
    CategoryChanged,
    ChecksRequested,
    Closed,
    Completed,
    Converted,
    ConvertedToDraft,
    Created,
    Deleted,
    Demilestoned,
    Dequeued,
    Dismissed,
    Edited,
    Enqueued,
    FieldAdded,
    FieldRemoved,
    InProgress,
    Labeled,
    Locked,
    Milestoned,
    Moved,
    Opened,
    Pinned,
    Prereleased,
    Published,
    Ready,
    ReadyForReview,
    Released,
    Reopened,
    Requested,
    RequestedAction,
    Rerequested,
    ReviewRequestRemoved,
    ReviewRequested,
    Stacked,
    Started,
    StatusChanged,
    Submitted,
    Synchronize,
    Transferred,
    Typed,
    Unanswered,
    Unassigned,
    Unlabeled,
    Unlocked,
    Unpinned,
    Unpublished,
    Untyped,
    Updated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SimpleEvent {
    Create,
    Delete,
    Deployment,
    DeploymentStatus,
    Fork,
    Gollum,
    PageBuild,
    Public,
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActivityEvent {
    BranchProtectionRule,
    CheckRun,
    CheckSuite,
    Discussion,
    DiscussionComment,
    IssueComment,
    Issues,
    Label,
    Milestone,
    Project,
    ProjectCard,
    ProjectColumn,
    PullRequestComment,
    PullRequestReview,
    PullRequestReviewComment,
    RegistryPackage,
    Release,
    Watch,
}

/// A reusable workflow contract describes how to invoke it. It does not replace
/// the caller's triggering event.
#[derive(Debug)]
pub enum Trigger {
    Push(Push),
    PullRequest(PullRequest),
    PullRequestTarget(PullRequest),
    MergeGroup {
        activities: Vec<Located<Activity>>,
        branches: Option<Filter>,
    },
    WorkflowRun {
        activities: Vec<Located<Activity>>,
        workflows: Vec<Located<String>>,
        branches: Option<Filter>,
    },
    ImageVersion {
        activities: Vec<Located<Activity>>,
        names: Vec<Located<String>>,
        versions: Vec<Located<String>>,
    },
    Simple(SimpleEvent),
    Activity {
        event: ActivityEvent,
        types: Vec<Located<Activity>>,
    },
    RepositoryDispatch {
        types: Vec<Located<String>>,
    },
    Schedule(Vec<Schedule>),
    Dispatch(Vec<Input<DispatchType>>),
    Call(Contract),
    Unsupported(Fragment),
}
