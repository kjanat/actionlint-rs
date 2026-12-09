use actionlint_workflow_model::{MappingPosition, TriggerEvent};

const WORKFLOW_ROOT_KEYS: &[&str] = &[
    "on",
    "name",
    "description",
    "run-name",
    "defaults",
    "env",
    "permissions",
    "concurrency",
    "jobs",
    "cache-mode",
];

pub(crate) const TRIGGER_EVENT_KEYS: &[&str] = &[
    "branch_protection_rule",
    "check_run",
    "check_suite",
    "create",
    "delete",
    "deployment",
    "deployment_status",
    "discussion",
    "discussion_comment",
    "fork",
    "gollum",
    "image_version",
    "issue_comment",
    "issues",
    "label",
    "merge_group",
    "milestone",
    "page_build",
    "project",
    "project_card",
    "project_column",
    "public",
    "pull_request",
    "pull_request_comment",
    "pull_request_review",
    "pull_request_review_comment",
    "pull_request_target",
    "push",
    "registry_package",
    "release",
    "repository_dispatch",
    "schedule",
    "status",
    "watch",
    "workflow_call",
    "workflow_dispatch",
    "workflow_run",
];

const TYPES_ONLY_KEYS: &[&str] = &["types"];
const EVENT_CONFIGURATION_KEYS: &[&str] = &[
    "types",
    "branches",
    "branches-ignore",
    "tags",
    "tags-ignore",
    "paths",
    "paths-ignore",
    "names",
    "versions",
    "workflows",
];
const NO_KEYS: &[&str] = &[];
const PUSH_KEYS: &[&str] = &[
    "branches",
    "branches-ignore",
    "tags",
    "tags-ignore",
    "paths",
    "paths-ignore",
];
const PULL_REQUEST_KEYS: &[&str] = &[
    "types",
    "branches",
    "branches-ignore",
    "paths",
    "paths-ignore",
];
const MERGE_GROUP_KEYS: &[&str] = &["types", "branches", "branches-ignore"];
const WORKFLOW_RUN_KEYS: &[&str] = &["types", "workflows", "branches", "branches-ignore"];
const IMAGE_VERSION_KEYS: &[&str] = &["types", "names", "versions"];

const PERMISSION_SCOPE_KEYS: &[&str] = &[
    "actions",
    "artifact-metadata",
    "attestations",
    "checks",
    "code-quality",
    "contents",
    "copilot-requests",
    "deployments",
    "discussions",
    "drives",
    "id-token",
    "issues",
    "models",
    "packages",
    "pages",
    "pull-requests",
    "repository-projects",
    "security-events",
    "statuses",
    "vulnerability-alerts",
];

const STEP_RUNNING_JOB_KEYS: &[&str] = &[
    "needs",
    "if",
    "strategy",
    "name",
    "runs-on",
    "timeout-minutes",
    "cancel-timeout-minutes",
    "continue-on-error",
    "container",
    "services",
    "env",
    "environment",
    "permissions",
    "concurrency",
    "outputs",
    "defaults",
    "steps",
    "snapshot",
    "cache-mode",
];

const REUSABLE_WORKFLOW_CALL_JOB_KEYS: &[&str] = &[
    "name",
    "uses",
    "with",
    "secrets",
    "needs",
    "if",
    "permissions",
    "concurrency",
    "strategy",
    "cache-mode",
];

const JOB_CONTAINER_KEYS: &[&str] = &["image", "options", "env", "ports", "volumes", "credentials"];
const SERVICE_CONTAINER_KEYS: &[&str] = &[
    "image",
    "options",
    "env",
    "ports",
    "volumes",
    "credentials",
    "entrypoint",
    "command",
];

const RUN_SCRIPT_STEP_KEYS: &[&str] = &[
    "name",
    "id",
    "if",
    "timeout-minutes",
    "run",
    "continue-on-error",
    "env",
    "working-directory",
    "shell",
    "background",
];
const USES_ACTION_STEP_KEYS: &[&str] = &[
    "name",
    "id",
    "if",
    "continue-on-error",
    "timeout-minutes",
    "uses",
    "with",
    "env",
    "background",
];
const WAIT_STEP_KEYS: &[&str] = &["name", "id", "continue-on-error", "wait"];
const WAIT_ALL_STEP_KEYS: &[&str] = &["name", "id", "continue-on-error", "wait-all"];
const CANCEL_STEP_KEYS: &[&str] = &["name", "id", "continue-on-error", "cancel"];
const PARALLEL_STEPS_KEYS: &[&str] = &["parallel"];
const UNDETERMINED_STEP_KEYS: &[&str] = &[
    "name",
    "id",
    "if",
    "timeout-minutes",
    "run",
    "continue-on-error",
    "env",
    "working-directory",
    "shell",
    "background",
    "uses",
    "with",
    "wait",
    "wait-all",
    "cancel",
    "parallel",
];
pub(crate) const STEP_KIND_KEYS: &[&str] =
    &["run", "uses", "wait", "wait-all", "cancel", "parallel"];

const ACTION_MANIFEST_ROOT_KEYS: &[&str] = &[
    "name",
    "author",
    "description",
    "inputs",
    "outputs",
    "runs",
    "branding",
];
const ACTION_INPUT_KEYS: &[&str] = &["description", "required", "default", "deprecationMessage"];
const CONTAINER_ACTION_RUNS_KEYS: &[&str] = &[
    "using",
    "image",
    "entrypoint",
    "args",
    "env",
    "pre-entrypoint",
    "pre-if",
    "post-entrypoint",
    "post-if",
];
const JAVASCRIPT_ACTION_RUNS_KEYS: &[&str] = &["using", "main", "pre", "pre-if", "post", "post-if"];
const COMPOSITE_ACTION_RUNS_KEYS: &[&str] = &["using", "steps"];
const PLUGIN_ACTION_RUNS_KEYS: &[&str] = &["plugin"];
const UNDETERMINED_ACTION_RUNS_KEYS: &[&str] = &[
    "using",
    "image",
    "entrypoint",
    "args",
    "env",
    "pre-entrypoint",
    "pre-if",
    "post-entrypoint",
    "post-if",
    "main",
    "pre",
    "post",
    "steps",
    "plugin",
];
const COMPOSITE_RUN_SCRIPT_STEP_KEYS: &[&str] = &[
    "name",
    "id",
    "if",
    "run",
    "env",
    "continue-on-error",
    "working-directory",
    "shell",
];
const COMPOSITE_USES_ACTION_STEP_KEYS: &[&str] = &[
    "name",
    "id",
    "if",
    "uses",
    "continue-on-error",
    "with",
    "env",
];
const UNDETERMINED_COMPOSITE_STEP_KEYS: &[&str] = &[
    "name",
    "id",
    "if",
    "run",
    "env",
    "continue-on-error",
    "working-directory",
    "shell",
    "uses",
    "with",
];
pub(crate) const COMPOSITE_STEP_KIND_KEYS: &[&str] = &["run", "uses"];

pub fn recognised_keys(position: MappingPosition) -> &'static [&'static str] {
    match position {
        MappingPosition::WorkflowRoot => WORKFLOW_ROOT_KEYS,
        MappingPosition::Triggers => TRIGGER_EVENT_KEYS,
        MappingPosition::EventConfiguration => EVENT_CONFIGURATION_KEYS,
        MappingPosition::ScheduleEntry => &["cron", "timezone"],
        MappingPosition::WorkflowCallTrigger => &["inputs", "secrets", "outputs"],
        MappingPosition::WorkflowCallInput => &["description", "type", "required", "default"],
        MappingPosition::WorkflowCallSecret => &["description", "required"],
        MappingPosition::WorkflowCallOutput | MappingPosition::ActionOutput => {
            &["description", "value"]
        }
        MappingPosition::WorkflowDispatchTrigger => &["inputs"],
        MappingPosition::WorkflowDispatchInput => {
            &["description", "type", "required", "default", "options"]
        }
        MappingPosition::RepositoryDispatchTrigger => TYPES_ONLY_KEYS,
        MappingPosition::Permissions => PERMISSION_SCOPE_KEYS,
        MappingPosition::Defaults => &["run"],
        MappingPosition::RunDefaults => &["shell", "working-directory"],
        MappingPosition::Concurrency => &["group", "cancel-in-progress", "queue"],
        MappingPosition::StepRunningJob => STEP_RUNNING_JOB_KEYS,
        MappingPosition::ReusableWorkflowCallJob => REUSABLE_WORKFLOW_CALL_JOB_KEYS,
        MappingPosition::Strategy => &["fail-fast", "max-parallel", "matrix"],
        MappingPosition::Matrix => &["include", "exclude"],
        MappingPosition::RunsOn => &["group", "labels"],
        MappingPosition::DeploymentEnvironment => &["name", "url", "deployment"],
        MappingPosition::JobContainer => JOB_CONTAINER_KEYS,
        MappingPosition::ServiceContainer => SERVICE_CONTAINER_KEYS,
        MappingPosition::ContainerCredentials => &["username", "password"],
        MappingPosition::Snapshot => &["image-name", "if", "version"],
        MappingPosition::RunScriptStep => RUN_SCRIPT_STEP_KEYS,
        MappingPosition::UsesActionStep => USES_ACTION_STEP_KEYS,
        MappingPosition::WaitStep => WAIT_STEP_KEYS,
        MappingPosition::WaitAllStep => WAIT_ALL_STEP_KEYS,
        MappingPosition::CancelStep => CANCEL_STEP_KEYS,
        MappingPosition::ParallelSteps => PARALLEL_STEPS_KEYS,
        MappingPosition::UndeterminedStep => UNDETERMINED_STEP_KEYS,
        MappingPosition::ActionManifestRoot => ACTION_MANIFEST_ROOT_KEYS,
        MappingPosition::ActionInput => ACTION_INPUT_KEYS,
        MappingPosition::ContainerActionRuns => CONTAINER_ACTION_RUNS_KEYS,
        MappingPosition::JavaScriptActionRuns => JAVASCRIPT_ACTION_RUNS_KEYS,
        MappingPosition::CompositeActionRuns => COMPOSITE_ACTION_RUNS_KEYS,
        MappingPosition::PluginActionRuns => PLUGIN_ACTION_RUNS_KEYS,
        MappingPosition::UndeterminedActionRuns => UNDETERMINED_ACTION_RUNS_KEYS,
        MappingPosition::Branding => &["icon", "color"],
        MappingPosition::CompositeRunScriptStep => COMPOSITE_RUN_SCRIPT_STEP_KEYS,
        MappingPosition::CompositeUsesActionStep => COMPOSITE_USES_ACTION_STEP_KEYS,
        MappingPosition::UndeterminedCompositeStep => UNDETERMINED_COMPOSITE_STEP_KEYS,
    }
}

pub fn required_keys(position: MappingPosition) -> &'static [&'static str] {
    match position {
        MappingPosition::WorkflowRoot => &["on", "jobs"],
        MappingPosition::ScheduleEntry => &["cron"],
        MappingPosition::WorkflowCallInput => &["type"],
        MappingPosition::WorkflowCallOutput => &["value"],
        MappingPosition::Concurrency => &["group"],
        MappingPosition::StepRunningJob => &["runs-on"],
        MappingPosition::ReusableWorkflowCallJob => &["uses"],
        MappingPosition::DeploymentEnvironment => &["name"],
        MappingPosition::Snapshot => &["image-name"],
        MappingPosition::RunScriptStep => &["run"],
        MappingPosition::UsesActionStep | MappingPosition::CompositeUsesActionStep => &["uses"],
        MappingPosition::WaitStep => &["wait"],
        MappingPosition::WaitAllStep => &["wait-all"],
        MappingPosition::CancelStep => &["cancel"],
        MappingPosition::ParallelSteps => &["parallel"],
        MappingPosition::ActionManifestRoot => &["runs"],
        MappingPosition::ContainerActionRuns => &["using", "image"],
        MappingPosition::JavaScriptActionRuns => &["using", "main"],
        MappingPosition::CompositeActionRuns => &["using", "steps"],
        MappingPosition::PluginActionRuns => &["plugin"],
        MappingPosition::CompositeRunScriptStep => &["run", "shell"],
        MappingPosition::Triggers
        | MappingPosition::EventConfiguration
        | MappingPosition::WorkflowCallTrigger
        | MappingPosition::WorkflowCallSecret
        | MappingPosition::WorkflowDispatchTrigger
        | MappingPosition::WorkflowDispatchInput
        | MappingPosition::RepositoryDispatchTrigger
        | MappingPosition::Permissions
        | MappingPosition::Defaults
        | MappingPosition::RunDefaults
        | MappingPosition::Strategy
        | MappingPosition::Matrix
        | MappingPosition::RunsOn
        | MappingPosition::JobContainer
        | MappingPosition::ServiceContainer
        | MappingPosition::ContainerCredentials
        | MappingPosition::UndeterminedStep
        | MappingPosition::ActionInput
        | MappingPosition::ActionOutput
        | MappingPosition::UndeterminedActionRuns
        | MappingPosition::Branding
        | MappingPosition::UndeterminedCompositeStep => &[],
    }
}

pub fn configuration_keys_of(event: TriggerEvent) -> &'static [&'static str] {
    match event {
        TriggerEvent::Push => PUSH_KEYS,
        TriggerEvent::PullRequest | TriggerEvent::PullRequestTarget => PULL_REQUEST_KEYS,
        TriggerEvent::MergeGroup => MERGE_GROUP_KEYS,
        TriggerEvent::WorkflowRun => WORKFLOW_RUN_KEYS,
        TriggerEvent::ImageVersion => IMAGE_VERSION_KEYS,
        _ if activity_types_of(event).is_empty() => NO_KEYS,
        TriggerEvent::BranchProtectionRule
        | TriggerEvent::CheckRun
        | TriggerEvent::CheckSuite
        | TriggerEvent::Create
        | TriggerEvent::Delete
        | TriggerEvent::Deployment
        | TriggerEvent::DeploymentStatus
        | TriggerEvent::Discussion
        | TriggerEvent::DiscussionComment
        | TriggerEvent::Fork
        | TriggerEvent::Gollum
        | TriggerEvent::IssueComment
        | TriggerEvent::Issues
        | TriggerEvent::Label
        | TriggerEvent::Milestone
        | TriggerEvent::PageBuild
        | TriggerEvent::Project
        | TriggerEvent::ProjectCard
        | TriggerEvent::ProjectColumn
        | TriggerEvent::Public
        | TriggerEvent::PullRequestComment
        | TriggerEvent::PullRequestReview
        | TriggerEvent::PullRequestReviewComment
        | TriggerEvent::RegistryPackage
        | TriggerEvent::Release
        | TriggerEvent::RepositoryDispatch
        | TriggerEvent::Schedule
        | TriggerEvent::Status
        | TriggerEvent::Watch
        | TriggerEvent::WorkflowCall
        | TriggerEvent::WorkflowDispatch => TYPES_ONLY_KEYS,
    }
}

pub fn activity_types_of(event: TriggerEvent) -> &'static [&'static str] {
    const CREATED_EDITED_DELETED: &[&str] = &["created", "edited", "deleted"];
    const PULL_REQUEST: &[&str] = &[
        "assigned",
        "unassigned",
        "labeled",
        "unlabeled",
        "opened",
        "edited",
        "closed",
        "reopened",
        "synchronize",
        "converted_to_draft",
        "locked",
        "unlocked",
        "enqueued",
        "dequeued",
        "milestoned",
        "demilestoned",
        "ready_for_review",
        "review_requested",
        "review_request_removed",
        "auto_merge_enabled",
        "auto_merge_disabled",
        "stacked",
    ];
    match event {
        TriggerEvent::BranchProtectionRule
        | TriggerEvent::DiscussionComment
        | TriggerEvent::IssueComment
        | TriggerEvent::Label
        | TriggerEvent::PullRequestComment
        | TriggerEvent::PullRequestReviewComment => CREATED_EDITED_DELETED,
        TriggerEvent::CheckRun => &["completed", "created", "rerequested", "requested_action"],
        TriggerEvent::CheckSuite => &["completed"],
        TriggerEvent::Discussion => &[
            "created",
            "edited",
            "deleted",
            "transferred",
            "pinned",
            "unpinned",
            "labeled",
            "unlabeled",
            "locked",
            "unlocked",
            "category_changed",
            "answered",
            "unanswered",
        ],
        TriggerEvent::ImageVersion => &["created", "ready", "deleted"],
        TriggerEvent::Issues => &[
            "opened",
            "edited",
            "deleted",
            "transferred",
            "pinned",
            "unpinned",
            "closed",
            "reopened",
            "assigned",
            "unassigned",
            "labeled",
            "unlabeled",
            "locked",
            "unlocked",
            "milestoned",
            "demilestoned",
            "field_added",
            "field_removed",
            "typed",
            "untyped",
        ],
        TriggerEvent::MergeGroup => &["checks_requested"],
        TriggerEvent::Milestone => &["created", "closed", "opened", "edited", "deleted"],
        TriggerEvent::Project => &["created", "closed", "reopened", "edited", "deleted"],
        TriggerEvent::ProjectCard => &["created", "moved", "converted", "edited", "deleted"],
        TriggerEvent::ProjectColumn => &["created", "updated", "moved", "deleted"],
        TriggerEvent::PullRequest | TriggerEvent::PullRequestTarget => PULL_REQUEST,
        TriggerEvent::PullRequestReview => &["submitted", "edited", "dismissed"],
        TriggerEvent::RegistryPackage => &["published", "updated"],
        TriggerEvent::Release => &[
            "published",
            "unpublished",
            "created",
            "edited",
            "deleted",
            "prereleased",
            "released",
        ],
        TriggerEvent::Watch => &["started"],
        TriggerEvent::WorkflowRun => &["requested", "completed", "in_progress"],
        TriggerEvent::Create
        | TriggerEvent::Delete
        | TriggerEvent::Deployment
        | TriggerEvent::DeploymentStatus
        | TriggerEvent::Fork
        | TriggerEvent::Gollum
        | TriggerEvent::PageBuild
        | TriggerEvent::Public
        | TriggerEvent::Push
        | TriggerEvent::RepositoryDispatch
        | TriggerEvent::Schedule
        | TriggerEvent::Status
        | TriggerEvent::WorkflowCall
        | TriggerEvent::WorkflowDispatch => NO_KEYS,
    }
}
