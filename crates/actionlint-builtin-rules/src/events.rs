use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, ReportedTextTag, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence, Trigger,
};
use actionlint_workflow_lowering::{activity_types_of, configuration_keys_of};
use actionlint_workflow_model::{
    TRIGGER_EVENT_NAMES, Trigger as TriggerDeclaration, TriggerConfiguration, TriggerEvent,
    TriggerEventName, TriggerFilter, TriggerFilterKind, WebhookTriggerConfiguration,
    WorkflowDispatchInputs,
};

use crate::github_probe_runs;
use crate::glob::filter_name;
use crate::source_text_edits::{close_spelling_rename, report_with_fix_when_available};

pub struct Events;

pub const ACTIVITY_TYPE_NOT_OF_EVENT: RuleCode = RuleCode {
    name: "activity-type-not-of-event",
    default_severity: Severity::Warning,
    reported_text_tags: &[ReportedTextTag::UnusedOrIgnored],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const FILTER_NOT_OF_EVENT: RuleCode = RuleCode {
    name: "filter-not-of-event",
    default_severity: Severity::Warning,
    reported_text_tags: &[ReportedTextTag::UnusedOrIgnored],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const FILTER_WITH_ITS_IGNORE_FILTER: RuleCode = RuleCode {
    name: "filter-with-its-ignore-filter",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const WORKFLOW_RUN_WITHOUT_WORKFLOWS: RuleCode = RuleCode {
    name: "workflow-run-without-workflows",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

/// GitHub rejects `workflow_run` with `workflows: []`.
///
/// - `workflows: []`: GitHub rejected the workflow file at load
///   ([probe file][empty-workflows-filter],
///   [run][empty-workflows-filter-run])
///
/// [empty-workflows-filter]: https://github.com/kjanat/actionlint-rs/blob/84cdb1bc0eac4c2c31a6bd154bfd6fda2cc127fd/.github/workflows/probe-empty-workflows-filter.yml
/// [empty-workflows-filter-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48080440478
pub const EMPTY_WORKFLOWS_FILTER: RuleCode = RuleCode {
    name: "empty-workflows-filter",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::EMPTY_WORKFLOWS_FILTER_PROBE],
        },
    ),
};

/// GitHub rejects `schedule: []`.
///
/// - `schedule: []`: GitHub rejected the workflow file at load
///   ([probe file][empty-schedule-sequence],
///   [run][empty-schedule-sequence-run])
///
/// [empty-schedule-sequence]: https://github.com/kjanat/actionlint-rs/blob/84cdb1bc0eac4c2c31a6bd154bfd6fda2cc127fd/.github/workflows/probe-empty-schedule-sequence.yml
/// [empty-schedule-sequence-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48080438051
pub const SCHEDULE_WITHOUT_ENTRIES: RuleCode = RuleCode {
    name: "schedule-without-entries",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::EMPTY_SCHEDULE_SEQUENCE_PROBE],
        },
    ),
};

pub const TOO_MANY_WORKFLOW_DISPATCH_INPUTS: RuleCode = RuleCode {
    name: "too-many-workflow-dispatch-inputs",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "events",
        description: "Check the activity types and filters of each trigger against what its event supports",
        codes: &[
            &ACTIVITY_TYPE_NOT_OF_EVENT,
            &FILTER_NOT_OF_EVENT,
            &FILTER_WITH_ITS_IGNORE_FILTER,
            &WORKFLOW_RUN_WITHOUT_WORKFLOWS,
            &TOO_MANY_WORKFLOW_DISPATCH_INPUTS,
            &EMPTY_WORKFLOWS_FILTER,
            &SCHEDULE_WITHOUT_ENTRIES,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project TriggerDeclaration,
        context: &RuleContext<'project, Trigger>,
        report: &mut Reporter,
    ) {
        let TriggerEventName::Known(event) = subject.event.value else {
            return;
        };
        let event_name = event_name(event);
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
                            "workflows lists no workflow, and GitHub Actions rejects an empty workflows filter",
                        ),
                        Some(_) => {}
                    }
                }
            }
            TriggerConfiguration::Unconfigured if event == TriggerEvent::WorkflowRun => {
                report_workflow_run_without_workflows(subject, report);
            }
            TriggerConfiguration::WorkflowDispatch(dispatch) => {
                let Some(WorkflowDispatchInputs::Declared(inputs)) = &dispatch.inputs else {
                    return;
                };
                let count = inputs.declarations.len();
                if count > MAXIMUM_WORKFLOW_DISPATCH_INPUTS {
                    report.report(
                        &TOO_MANY_WORKFLOW_DISPATCH_INPUTS,
                        inputs.span,
                        format!(
                            "workflow_dispatch declares {count} inputs, and GitHub Actions accepts at most {MAXIMUM_WORKFLOW_DISPATCH_INPUTS}"
                        ),
                    );
                }
            }
            TriggerConfiguration::Schedule(entries) if entries.is_empty() => report.report(
                &SCHEDULE_WITHOUT_ENTRIES,
                subject.span,
                "schedule lists no cron entry, and GitHub Actions rejects an empty schedule",
            ),
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowCall(_)
            | TriggerConfiguration::RepositoryDispatch(_) => {}
        }
    }
}

fn event_name(event: TriggerEvent) -> &'static str {
    TRIGGER_EVENT_NAMES
        .iter()
        .find(|(known, _)| *known == event)
        .map_or("", |(_, name)| name)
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
        DiagnosticWording::stating(
            "workflow_run has no workflows filter, so no workflow run triggers it",
        )
        .with_help("list the workflow names under workflows"),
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
        for entry in &types.types {
            if supported_types.contains(&entry.text.value.as_str()) {
                continue;
            }
            let message = if supported_types.is_empty() {
                DiagnosticWording::stating(format!(
                    "{event_name} has no activity types, so GitHub Actions ignores \"{}\"",
                    entry.text.value
                ))
            } else {
                DiagnosticWording::stating(format!(
                    "\"{}\" is not an activity type of {event_name}, so GitHub Actions ignores it",
                    entry.text.value
                ))
                .with_help(format!("the types are {}", quoted_list(supported_types)))
            };
            let unlisted_types = supported_types.iter().copied().filter(|supported| {
                !types
                    .types
                    .iter()
                    .any(|listed| listed.text.value == *supported)
            });
            report_with_fix_when_available(
                report,
                &ACTIVITY_TYPE_NOT_OF_EVENT,
                entry.text.span,
                message,
                close_spelling_rename(context, entry.text.span, &entry.text.value, unlisted_types),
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
                format!(
                    "{event_name} does not support the {name} filter, so GitHub Actions ignores it"
                ),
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
                    "{event_name} has both {} and {}, and GitHub Actions accepts only one of them",
                    filter_name(including),
                    filter_name(ignoring)
                ))
                .with_help(format!(
                    "negate patterns with \"!\" in {} instead",
                    filter_name(including)
                )),
            );
        }
    }
}
