use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    BlockSite, BlockView, CacheModeDeclaration, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, ScopeOwner,
};
use actionlint_workflow_model::{
    CacheMode, Job, Spanned, TRIGGER_EVENT_NAMES, TriggerEvent, TriggerEventName, Workflow,
};

pub struct CacheWriteUntrusted;

pub const CACHE_WRITES_ON_LOW_TRUST_TRIGGER: RuleCode = RuleCode {
    name: "cache-writes-on-low-trust-trigger",
    default_severity: Severity::Warning,
};

// The trust classes follow cacheEventClasses in upstream/actionlint internal/checking/cachepolicy/trust.go:34 and https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#cache-access-for-low-trust-workflow-triggers
fn is_low_trust(event: TriggerEvent) -> bool {
    !matches!(
        event,
        TriggerEvent::Create
            | TriggerEvent::Delete
            | TriggerEvent::MergeGroup
            | TriggerEvent::PageBuild
            | TriggerEvent::PullRequest
            | TriggerEvent::PullRequestReview
            | TriggerEvent::PullRequestReviewComment
            | TriggerEvent::Push
            | TriggerEvent::RegistryPackage
            | TriggerEvent::Release
            | TriggerEvent::RepositoryDispatch
            | TriggerEvent::Schedule
            | TriggerEvent::WorkflowCall
            | TriggerEvent::WorkflowDispatch
    )
}

impl Rule for CacheWriteUntrusted {
    type Subject = CacheModeDeclaration;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "cache-write-untrusted",
        description: "Report a cache-mode that grants cache writes in a workflow that low-trust events start",
        codes: &[&CACHE_WRITES_ON_LOW_TRUST_TRIGGER],
    };

    fn check<'project>(
        &self,
        subject: &BlockView<'project, Spanned<CacheMode>>,
        context: &RuleContext<'project, CacheModeDeclaration>,
        report: &mut Reporter,
    ) {
        if !matches!(
            subject.block.value,
            CacheMode::ReadAndWrite | CacheMode::WriteOnly
        ) {
            return;
        }
        let workflow = match context.scope().owner {
            ScopeOwner::Workflow { workflow } | ScopeOwner::Job { workflow, .. } => workflow,
            ScopeOwner::DocumentFile | ScopeOwner::Steps(_) | ScopeOwner::ActionManifest { .. } => {
                return;
            }
        };
        let reaches_unguarded_job = match subject.site {
            BlockSite::Job { job } => job.condition.is_none(),
            BlockSite::Workflow => {
                jobs(workflow).any(|job| job.condition.is_none() && job.cache_mode.is_none())
            }
        };
        if !reaches_unguarded_job {
            return;
        }
        let mut events: Vec<&str> = workflow
            .triggers
            .iter()
            .flat_map(|triggers| &triggers.triggers)
            .filter_map(|trigger| match &trigger.event.value {
                TriggerEventName::Known(event) if is_low_trust(*event) => TRIGGER_EVENT_NAMES
                    .iter()
                    .find(|(known, _)| known == event)
                    .map(|(_, name)| *name),
                TriggerEventName::Known(_) | TriggerEventName::Unrecognized(_) => None,
            })
            .collect();
        events.sort_unstable();
        events.dedup();
        if events.is_empty() {
            return;
        }
        report.report(
            &CACHE_WRITES_ON_LOW_TRUST_TRIGGER,
            subject.block.span,
            format!(
                "cache-mode grants cache writes, and the low-trust {} {} this workflow; untrusted input can poison caches that privileged workflows restore, so use read or none",
                events
                    .iter()
                    .map(|event| format!("\"{event}\""))
                    .collect::<Vec<_>>()
                    .join(", "),
                if events.len() == 1 { "event starts" } else { "events start" }
            ),
        );
    }
}

fn jobs(workflow: &Workflow) -> impl Iterator<Item = &Job> {
    workflow.jobs.iter().flat_map(|jobs| &jobs.jobs)
}
