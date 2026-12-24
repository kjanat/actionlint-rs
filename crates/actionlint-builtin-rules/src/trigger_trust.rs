use actionlint_workflow_documents::model::{
    TRIGGER_EVENT_NAMES, TriggerEvent, TriggerEventName, Workflow,
};

/// The trust classes follow `cacheEventClasses` in the Go implementation and the GitHub
/// documentation.
///
/// - `cacheEventClasses`: [`trust.go`, line 34][cache-event-classes]
/// - the GitHub documentation: [cache access for low-trust workflow triggers][low-trust-triggers]
///
/// [cache-event-classes]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/cachepolicy/trust.go#L34
/// [low-trust-triggers]: https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#cache-access-for-low-trust-workflow-triggers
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

pub(crate) fn low_trust_event_names(workflow: &Workflow) -> Vec<&'static str> {
    let mut events: Vec<&'static str> = workflow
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
    events
}
