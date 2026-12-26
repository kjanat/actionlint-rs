use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::DistinctValues;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::SpellingCandidates;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Trigger;
use actionlint_workflow_documents::model::Trigger as TriggerDeclaration;
use actionlint_workflow_documents::model::TriggerConfiguration;
use actionlint_workflow_documents::model::TriggerEvent;
use actionlint_workflow_documents::model::TriggerEventName;
use actionlint_workflow_documents::model::TriggerFilter;
use actionlint_workflow_documents::model::TriggerFilterKind;
use actionlint_workflow_documents::model::WebhookTriggerConfiguration;
use actionlint_workflow_documents::model::WorkflowDispatchInputs;
use actionlint_workflow_documents::model::activity_types_of;
use actionlint_workflow_documents::model::configuration_keys_of;

use crate::glob::filter_name;
use crate::source_text_edits::misspelled_name_wording;
use crate::source_text_edits::rename_to_close_spelling;
use crate::source_text_edits::report_with_fix_when_available;

pub struct Events;

pub const ACTIVITY_TYPE_NOT_OF_EVENT: RuleCode =
    RuleCode::new("activity-type-not-of-event", Severity::Warning).reporting_text_without_effect();

pub const FILTER_NOT_OF_EVENT: RuleCode =
    RuleCode::new("filter-not-of-event", Severity::Warning).reporting_text_without_effect();

/// GitHub rejects a filter together with its `-ignore` filter at load. Runs 49587890887 and
/// 49587853305 rejected both orders, and run 49587879696 rejected the pair under an event that
/// supports neither filter.
pub const FILTER_WITH_ITS_IGNORE_FILTER: RuleCode =
    RuleCode::new("filter-with-its-ignore-filter", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const WORKFLOW_RUN_WITHOUT_WORKFLOWS: RuleCode =
    RuleCode::new("workflow-run-without-workflows", Severity::Error);

/// GitHub rejects `workflow_run` with `workflows: []` at load.
///
/// ```yaml
/// on:
///   workflow_run:
///     workflows: []
/// ```
pub const EMPTY_WORKFLOWS_FILTER: RuleCode =
    RuleCode::new("empty-workflows-filter", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// GitHub rejects `schedule: []` at load.
pub const SCHEDULE_WITHOUT_ENTRIES: RuleCode =
    RuleCode::new("schedule-without-entries", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// GitHub run 49587863363 rejected `workflow_dispatch` with 26 inputs at load.
pub const TOO_MANY_WORKFLOW_DISPATCH_INPUTS: RuleCode =
    RuleCode::new("too-many-workflow-dispatch-inputs", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// workflow_dispatch takes at most 25 inputs:
/// https://github.blog/changelog/2025-12-04-actions-workflow-dispatch-workflows-now-support-25-inputs
const MAXIMUM_WORKFLOW_DISPATCH_INPUTS: usize = 25;

const FILTER_PAIRS: [(TriggerFilterKind, TriggerFilterKind); 3] = [
    (
        TriggerFilterKind::Branches,
        TriggerFilterKind::BranchesIgnore,
    ),
    (TriggerFilterKind::Tags, TriggerFilterKind::TagsIgnore),
    (TriggerFilterKind::Paths, TriggerFilterKind::PathsIgnore),
];

impl Rule for Events {
    type Subject = Trigger;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "events",
        "Check the activity types and filters of each trigger against what its event supports",
        &[
            &ACTIVITY_TYPE_NOT_OF_EVENT,
            &FILTER_NOT_OF_EVENT,
            &FILTER_WITH_ITS_IGNORE_FILTER,
            &WORKFLOW_RUN_WITHOUT_WORKFLOWS,
            &TOO_MANY_WORKFLOW_DISPATCH_INPUTS,
            &EMPTY_WORKFLOWS_FILTER,
            &SCHEDULE_WITHOUT_ENTRIES,
        ],
    );

    fn check<'project>(
        &self,
        subject: &&'project TriggerDeclaration,
        context: &RuleContext<'project, Trigger>,
        report: &mut Reporter,
    ) {
        let TriggerEventName::Known(event) = subject.event.value else {
            return;
        };
        let event_name = event.name();
        match &subject.configuration {
            TriggerConfiguration::Webhook(webhook) => {
                check_webhook(context, event, event_name, webhook, report);
                if event == TriggerEvent::WorkflowRun {
                    let workflows = webhook
                        .filters
                        .iter()
                        .find(|filter| filter.kind.value == TriggerFilterKind::Workflows);
                    match workflows {
                        None => report_workflow_run_without_workflows(subject, report),
                        Some(filter) if filter.patterns.is_empty() => report.report(
                            &EMPTY_WORKFLOWS_FILTER,
                            filter.span,
                            "workflow_run lists no workflow name",
                        ),
                        Some(_) => {}
                    }
                }
            }
            TriggerConfiguration::Unconfigured if event == TriggerEvent::WorkflowRun => {
                report_workflow_run_without_workflows(subject, report);
            }
            TriggerConfiguration::WorkflowDispatch(dispatch) => {
                let Some(entry) = &dispatch.inputs else {
                    return;
                };
                let WorkflowDispatchInputs::Declared(inputs) = &entry.inputs else {
                    return;
                };
                let count = inputs.declarations.len();
                if count > MAXIMUM_WORKFLOW_DISPATCH_INPUTS {
                    report.report(
                        &TOO_MANY_WORKFLOW_DISPATCH_INPUTS,
                        entry.key_span,
                        DiagnosticWording::stating(format!(
                            "workflow_dispatch has {count} inputs, the maximum is {MAXIMUM_WORKFLOW_DISPATCH_INPUTS}"
                        )),
                    );
                }
            }
            TriggerConfiguration::Schedule(schedule) if schedule.entries.is_empty() => report
                .report(
                    &SCHEDULE_WITHOUT_ENTRIES,
                    schedule.span,
                    "schedule has no cron entry",
                ),
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowCall(_)
            | TriggerConfiguration::RepositoryDispatch(_) => {}
        }
    }
}

fn quoted_list(items: &[&str]) -> String {
    items
        .iter()
        .map(|item| format!("\"{item}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

fn report_workflow_run_without_workflows(trigger: &TriggerDeclaration, report: &mut Reporter) {
    report.report(
        &WORKFLOW_RUN_WITHOUT_WORKFLOWS,
        trigger.event.span,
        DiagnosticWording::stating("workflow_run never starts without a list of workflows"),
    );
}

/// The runner reads every event except `workflow_call` with `workflow-root`, which accepts any
/// configuration and ignores what an event does not support.
///
/// - [`workflow-v1.0.json`, lines 185 to 192][on-mapping-loose-keys]
///
/// [on-mapping-loose-keys]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/workflow-v1.0.json#L185-L192
fn check_webhook(
    context: &RuleContext<'_, Trigger>,
    event: TriggerEvent,
    event_name: &str,
    webhook: &WebhookTriggerConfiguration,
    report: &mut Reporter,
) {
    let supported_types = activity_types_of(event);
    if let Some(types) = &webhook.activity_types {
        let listed_types: DistinctValues<&str> = types
            .types
            .iter()
            .map(|listed| listed.text.value.as_str())
            .collect();
        let unlisted_types = SpellingCandidates::new(
            supported_types
                .iter()
                .copied()
                .filter(|supported| !listed_types.contains(supported)),
        );
        for entry in &types.types {
            if supported_types.contains(&entry.text.value.as_str()) {
                continue;
            }
            let close = unlisted_types.single_close_spelling(&entry.text.value);
            let message = if let Some(close) = &close {
                misspelled_name_wording(&entry.text.value, close.candidate)
            } else if supported_types.is_empty() {
                DiagnosticWording::stating(format!(
                    "{event_name} has no activity types, so GitHub ignores \"{}\"",
                    entry.text.value
                ))
            } else {
                DiagnosticWording::stating(format!(
                    "{event_name} has no activity type \"{}\", so GitHub ignores it",
                    entry.text.value
                ))
                .with_help(format!("the types are {}", quoted_list(supported_types)))
            };
            report_with_fix_when_available(
                report,
                &ACTIVITY_TYPE_NOT_OF_EVENT,
                entry.text.span,
                message,
                close.and_then(|close| {
                    rename_to_close_spelling(context, entry.text.span, &entry.text.value, close)
                }),
            );
        }
    }
    let supported_keys = configuration_keys_of(event);
    for filter in &webhook.filters {
        let name = filter_name(filter.kind.value);
        if !supported_keys.contains(&name) {
            report.report(
                &FILTER_NOT_OF_EVENT,
                filter.kind.span,
                format!("{event_name} has no {name} filter, so GitHub ignores it"),
            );
        }
    }
    for (including, ignoring) in FILTER_PAIRS {
        let find = |kind| {
            webhook
                .filters
                .iter()
                .find(|filter: &&TriggerFilter| filter.kind.value == kind)
        };
        if let (Some(_), Some(ignore)) = (find(including), find(ignoring)) {
            report.report(
                &FILTER_WITH_ITS_IGNORE_FILTER,
                ignore.kind.span,
                DiagnosticWording::stating(format!(
                    "{event_name} can't have both {} and {}",
                    filter_name(including),
                    filter_name(ignoring)
                ))
                .with_help(format!(
                    "put \"!\" before a pattern in {} to exclude it",
                    filter_name(including)
                )),
            );
        }
    }
}
