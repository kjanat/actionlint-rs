use actionlint_glob_matching::FilterPattern;
use actionlint_glob_matching::FilterPatternProblemKind;
use actionlint_source_text::Span;

use crate::model::source_values::DeclarationSection;
use crate::model::source_values::ScalarValue;
use crate::model::source_values::Spanned;
use crate::model::source_values::Templated;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TriggerEvent {
    BranchProtectionRule,
    CheckRun,
    CheckSuite,
    Create,
    Delete,
    Deployment,
    DeploymentStatus,
    Discussion,
    DiscussionComment,
    Fork,
    Gollum,
    ImageVersion,
    IssueComment,
    Issues,
    Label,
    MergeGroup,
    Milestone,
    PageBuild,
    Project,
    ProjectCard,
    ProjectColumn,
    Public,
    PullRequest,
    PullRequestComment,
    PullRequestReview,
    PullRequestReviewComment,
    PullRequestTarget,
    Push,
    RegistryPackage,
    Release,
    RepositoryDispatch,
    Schedule,
    Status,
    Watch,
    WorkflowCall,
    WorkflowDispatch,
    WorkflowRun,
}

pub const TRIGGER_EVENT_NAMES: [(TriggerEvent, &str); 37] = [
    (TriggerEvent::BranchProtectionRule, "branch_protection_rule"),
    (TriggerEvent::CheckRun, "check_run"),
    (TriggerEvent::CheckSuite, "check_suite"),
    (TriggerEvent::Create, "create"),
    (TriggerEvent::Delete, "delete"),
    (TriggerEvent::Deployment, "deployment"),
    (TriggerEvent::DeploymentStatus, "deployment_status"),
    (TriggerEvent::Discussion, "discussion"),
    (TriggerEvent::DiscussionComment, "discussion_comment"),
    (TriggerEvent::Fork, "fork"),
    (TriggerEvent::Gollum, "gollum"),
    (TriggerEvent::ImageVersion, "image_version"),
    (TriggerEvent::IssueComment, "issue_comment"),
    (TriggerEvent::Issues, "issues"),
    (TriggerEvent::Label, "label"),
    (TriggerEvent::MergeGroup, "merge_group"),
    (TriggerEvent::Milestone, "milestone"),
    (TriggerEvent::PageBuild, "page_build"),
    (TriggerEvent::Project, "project"),
    (TriggerEvent::ProjectCard, "project_card"),
    (TriggerEvent::ProjectColumn, "project_column"),
    (TriggerEvent::Public, "public"),
    (TriggerEvent::PullRequest, "pull_request"),
    (TriggerEvent::PullRequestComment, "pull_request_comment"),
    (TriggerEvent::PullRequestReview, "pull_request_review"),
    (
        TriggerEvent::PullRequestReviewComment,
        "pull_request_review_comment",
    ),
    (TriggerEvent::PullRequestTarget, "pull_request_target"),
    (TriggerEvent::Push, "push"),
    (TriggerEvent::RegistryPackage, "registry_package"),
    (TriggerEvent::Release, "release"),
    (TriggerEvent::RepositoryDispatch, "repository_dispatch"),
    (TriggerEvent::Schedule, "schedule"),
    (TriggerEvent::Status, "status"),
    (TriggerEvent::Watch, "watch"),
    (TriggerEvent::WorkflowCall, "workflow_call"),
    (TriggerEvent::WorkflowDispatch, "workflow_dispatch"),
    (TriggerEvent::WorkflowRun, "workflow_run"),
];

impl TriggerEvent {
    /// The key of the event under `on`, in the spelling of the GitHub documentation.
    pub fn name(self) -> &'static str {
        TRIGGER_EVENT_NAMES
            .iter()
            .find(|(known, _)| *known == self)
            .map_or("", |(_, name)| name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActivityType {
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

pub const ACTIVITY_TYPE_NAMES: [(ActivityType, &str); 51] = [
    (ActivityType::Answered, "answered"),
    (ActivityType::Assigned, "assigned"),
    (ActivityType::AutoMergeDisabled, "auto_merge_disabled"),
    (ActivityType::AutoMergeEnabled, "auto_merge_enabled"),
    (ActivityType::CategoryChanged, "category_changed"),
    (ActivityType::ChecksRequested, "checks_requested"),
    (ActivityType::Closed, "closed"),
    (ActivityType::Completed, "completed"),
    (ActivityType::Converted, "converted"),
    (ActivityType::ConvertedToDraft, "converted_to_draft"),
    (ActivityType::Created, "created"),
    (ActivityType::Deleted, "deleted"),
    (ActivityType::Demilestoned, "demilestoned"),
    (ActivityType::Dequeued, "dequeued"),
    (ActivityType::Dismissed, "dismissed"),
    (ActivityType::Edited, "edited"),
    (ActivityType::Enqueued, "enqueued"),
    (ActivityType::FieldAdded, "field_added"),
    (ActivityType::FieldRemoved, "field_removed"),
    (ActivityType::InProgress, "in_progress"),
    (ActivityType::Labeled, "labeled"),
    (ActivityType::Locked, "locked"),
    (ActivityType::Milestoned, "milestoned"),
    (ActivityType::Moved, "moved"),
    (ActivityType::Opened, "opened"),
    (ActivityType::Pinned, "pinned"),
    (ActivityType::Prereleased, "prereleased"),
    (ActivityType::Published, "published"),
    (ActivityType::Ready, "ready"),
    (ActivityType::ReadyForReview, "ready_for_review"),
    (ActivityType::Released, "released"),
    (ActivityType::Reopened, "reopened"),
    (ActivityType::Requested, "requested"),
    (ActivityType::RequestedAction, "requested_action"),
    (ActivityType::Rerequested, "rerequested"),
    (ActivityType::ReviewRequestRemoved, "review_request_removed"),
    (ActivityType::ReviewRequested, "review_requested"),
    (ActivityType::Stacked, "stacked"),
    (ActivityType::Started, "started"),
    (ActivityType::Submitted, "submitted"),
    (ActivityType::Synchronize, "synchronize"),
    (ActivityType::Transferred, "transferred"),
    (ActivityType::Typed, "typed"),
    (ActivityType::Unanswered, "unanswered"),
    (ActivityType::Unassigned, "unassigned"),
    (ActivityType::Unlabeled, "unlabeled"),
    (ActivityType::Unlocked, "unlocked"),
    (ActivityType::Unpinned, "unpinned"),
    (ActivityType::Unpublished, "unpublished"),
    (ActivityType::Untyped, "untyped"),
    (ActivityType::Updated, "updated"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerForm {
    SingleEvent,
    EventSequence,
    EventMapping,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Triggers {
    pub span: Span,
    pub form: TriggerForm,
    pub triggers: Vec<Trigger>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerEventName {
    Known(TriggerEvent),
    Unrecognized(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trigger {
    pub span: Span,
    pub event: Spanned<TriggerEventName>,
    pub configuration: TriggerConfiguration,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TriggerConfiguration {
    Unconfigured,
    Unreadable,
    Webhook(WebhookTriggerConfiguration),
    Schedule(ScheduleEntries),
    WorkflowCall(WorkflowCallConfiguration),
    WorkflowDispatch(WorkflowDispatchConfiguration),
    RepositoryDispatch(RepositoryDispatchConfiguration),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WebhookTriggerConfiguration {
    pub span: Span,
    pub activity_types: Option<ActivityTypes>,
    pub filters: Vec<TriggerFilter>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityTypes {
    pub span: Span,
    pub types: Vec<ActivityTypeEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityTypeEntry {
    pub text: Spanned<String>,
    pub activity_type: Option<ActivityType>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TriggerFilterKind {
    Branches,
    BranchesIgnore,
    Tags,
    TagsIgnore,
    Paths,
    PathsIgnore,
    Names,
    Versions,
    Workflows,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggerFilter {
    pub span: Span,
    pub kind: Spanned<TriggerFilterKind>,
    pub patterns_span: Span,
    pub patterns: Vec<TriggerFilterPattern>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggerFilterPattern {
    pub text: Spanned<String>,
    pub pattern: ParsedFilterPattern,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParsedFilterPattern {
    Parsed(FilterPattern),
    Invalid {
        problems: Vec<Spanned<FilterPatternProblemKind>>,
    },
    NotParsed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleEntries {
    pub span: Span,
    pub entries: Vec<ScheduleEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleEntry {
    pub span: Span,
    pub cron: Option<Spanned<String>>,
    pub timezone: Option<Spanned<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowCallConfiguration {
    pub span: Span,
    pub inputs: Option<DeclarationSection<WorkflowCallInput>>,
    pub secrets: Option<DeclarationSection<WorkflowCallSecret>>,
    pub outputs: Option<DeclarationSection<WorkflowCallOutput>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowCallInputType {
    String,
    Boolean,
    Number,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowCallInput {
    pub span: Span,
    pub name: Spanned<String>,
    pub description: Option<Spanned<String>>,
    pub input_type: Option<Spanned<WorkflowCallInputType>>,
    pub required: Option<Spanned<bool>>,
    pub default: Option<Templated<ScalarValue>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowCallSecret {
    pub span: Span,
    pub name: Spanned<String>,
    pub description: Option<Spanned<String>>,
    pub required: Option<Spanned<bool>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowCallOutput {
    pub span: Span,
    pub name: Spanned<String>,
    pub description: Option<Spanned<String>>,
    pub value: Option<Templated<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowDispatchConfiguration {
    pub span: Span,
    pub inputs: Option<WorkflowDispatchInputsEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowDispatchInputsEntry {
    pub key_span: Span,
    pub inputs: WorkflowDispatchInputs,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WorkflowDispatchInputs {
    Declared(DeclarationSection<WorkflowDispatchInput>),
    Null { span: Span },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowDispatchInputType {
    String,
    Boolean,
    Number,
    Environment,
    Choice,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowDispatchInput {
    pub span: Span,
    pub name: Spanned<String>,
    pub definition: WorkflowDispatchInputDefinition,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WorkflowDispatchInputDefinition {
    Null,
    Mapping(WorkflowDispatchInputProperties),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowDispatchInputProperties {
    pub description: Option<Spanned<String>>,
    pub input_type: Option<Spanned<WorkflowDispatchInputType>>,
    pub required: Option<Spanned<bool>>,
    pub default: Option<Spanned<ScalarValue>>,
    pub options: Option<Spanned<Vec<Spanned<String>>>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RepositoryDispatchConfiguration {
    pub span: Span,
    pub types: Option<Spanned<Vec<Spanned<String>>>>,
}
