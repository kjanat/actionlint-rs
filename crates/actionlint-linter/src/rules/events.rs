use std::cell::LazyCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use crate::interface::ProposedEdit;
use crate::interface::ProposedFix;
use crate::interface::Reporter;
use crate::interface::Rule;
use crate::interface::RuleCode;
use crate::interface::RuleContext;
use crate::interface::RuleMetadata;
use crate::subjects::Trigger;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::SpellingCandidates;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow::model::Spanned;
use actionlint_workflow::model::Trigger as TriggerDeclaration;
use actionlint_workflow::model::TriggerConfiguration;
use actionlint_workflow::model::TriggerEvent;
use actionlint_workflow::model::TriggerEventName;
use actionlint_workflow::model::TriggerFilter;
use actionlint_workflow::model::TriggerFilterKind;
use actionlint_workflow::model::WebhookTriggerConfiguration;
use actionlint_workflow::model::WorkflowDispatchInputs;
use actionlint_workflow::model::activity_types_of;
use actionlint_workflow::model::configuration_keys_of;
use actionlint_yaml::CollectionStyle;

use crate::rules::edits::editable_source_text;
use crate::rules::edits::misspelled_name_wording;
use crate::rules::edits::rename_to_close_spelling;
use crate::rules::edits::report_with_fix_when_available;
use crate::rules::glob::filter_name;

pub struct Events;

pub const ACTIVITY_TYPE_NOT_OF_EVENT: RuleCode =
    RuleCode::new("activity-type-not-of-event", Severity::Warning).reporting_text_without_effect();

/// Activity types filter a single event. Repeating one adds no matching activity.
/// <https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#onevent_nametypes>
pub const DUPLICATE_ACTIVITY_TYPE: RuleCode =
    RuleCode::new("duplicate-activity-type", Severity::Warning).reporting_text_without_effect();

pub const FILTER_NOT_OF_EVENT: RuleCode =
    RuleCode::new("filter-not-of-event", Severity::Warning).reporting_text_without_effect();

/// GitHub rejects a filter together with its `-ignore` filter at load. Runs 49587890887 and
/// 49587853305 rejected both orders, and run 49587879696 rejected the pair under an event that
/// supports neither filter.
pub const FILTER_WITH_ITS_IGNORE_FILTER: RuleCode =
    RuleCode::load_error("filter-with-its-ignore-filter");

pub const WORKFLOW_RUN_WITHOUT_WORKFLOWS: RuleCode =
    RuleCode::new("workflow-run-without-workflows", Severity::Error);

/// GitHub rejects `workflow_run` with `workflows: []` at load.
///
/// ```yaml
/// on:
///   workflow_run:
///     workflows: []
/// ```
pub const EMPTY_WORKFLOWS_FILTER: RuleCode = RuleCode::load_error("empty-workflows-filter");

/// GitHub rejects `schedule: []` at load.
pub const SCHEDULE_WITHOUT_ENTRIES: RuleCode = RuleCode::load_error("schedule-without-entries");

/// GitHub run 49587863363 rejected `workflow_dispatch` with 26 inputs at load.
pub const TOO_MANY_WORKFLOW_DISPATCH_INPUTS: RuleCode =
    RuleCode::load_error("too-many-workflow-dispatch-inputs");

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
        "Check each trigger for duplicate or unsupported activity types and unsupported filters",
        &[
            &ACTIVITY_TYPE_NOT_OF_EVENT,
            &DUPLICATE_ACTIVITY_TYPE,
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
            TriggerConfiguration::RepositoryDispatch(dispatch) => {
                if let Some(types) = &dispatch.types {
                    check_duplicate_activity_types(
                        context,
                        event_name,
                        types.span,
                        &types.value,
                        report,
                    );
                }
            }
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowCall(_) => {}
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
        let listed_types = check_duplicate_activity_types(
            context,
            event_name,
            types.span,
            types.types.iter().map(|entry| &entry.text),
            report,
        );
        let unlisted_types = SpellingCandidates::new(
            supported_types
                .iter()
                .copied()
                .filter(|supported| !listed_types.contains_key(supported)),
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
                close
                    .filter(|_| {
                        listed_types.get(entry.text.value.as_str()) == Some(&entry.text.span)
                    })
                    .and_then(|close| {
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

#[derive(Clone, Copy)]
enum ItemRemoval {
    BlockLine,
    PrecedingComma,
    FollowingComma,
}

fn check_duplicate_activity_types<'a>(
    context: &RuleContext<'_, Trigger>,
    event_name: &str,
    list: Span,
    entries: impl IntoIterator<Item = &'a Spanned<String>>,
    report: &mut Reporter,
) -> HashMap<&'a str, Span> {
    let mut first = HashMap::new();
    // Every repeat must use the same side so adjacent removals never share a comma.
    // In a commented flow list, the preceding comma can belong to another line.
    let removal = LazyCell::new(|| {
        let yaml = &context.scope().document.layout().yaml_stream;
        let sequence = yaml.node_at_span(list)?.node.as_sequence()?;
        Some(match sequence.style {
            CollectionStyle::Block => ItemRemoval::BlockLine,
            CollectionStyle::Flow
                if yaml
                    .comments
                    .iter()
                    .any(|comment| list.contains_span(comment.span)) =>
            {
                ItemRemoval::FollowingComma
            }
            CollectionStyle::Flow => ItemRemoval::PrecedingComma,
        })
    });
    for entry in entries {
        let name = entry.value.as_str();
        if let Entry::Vacant(slot) = first.entry(name) {
            slot.insert(entry.span);
            continue;
        }
        report_with_fix_when_available(
            report,
            &DUPLICATE_ACTIVITY_TYPE,
            entry.span,
            format!("The \"{event_name}\" trigger lists \"{name}\" more than once"),
            removal
                .and_then(|removal| activity_type_removal(context, entry.span, removal))
                .map(|span| ProposedFix {
                    title: format!("Remove duplicate activity type \"{name}\""),
                    applicability: FixApplicability::Safe,
                    edits: vec![ProposedEdit {
                        span,
                        replacement: String::new(),
                    }],
                }),
        );
    }
    first
}

fn activity_type_removal(
    context: &RuleContext<'_, Trigger>,
    entry: Span,
    removal: ItemRemoval,
) -> Option<Span> {
    let written = editable_source_text(context, entry)?;
    if written.contains(['\n', '\r']) || written.starts_with(['&', '*', '!']) {
        return None;
    }
    let source = context.scope().document.source().text();
    let before = &source[..entry.start().to_usize()];
    let end = entry.end().to_usize();
    let after = source[end..].trim_start_matches([' ', '\t']);
    match removal {
        ItemRemoval::PrecedingComma => {
            let previous = before.trim_ascii_end().strip_suffix(',')?;
            return Some(Span::between_offsets_saturating(previous.len(), end));
        }
        ItemRemoval::FollowingComma => {
            let next = after
                .split(['\r', '\n'])
                .map(str::trim_ascii_start)
                .find(|line| !line.is_empty() && !line.starts_with('#'))?;
            if next.starts_with(']') {
                // YAML accepts the trailing comma after the previous item.
                return Some(entry);
            }
            let rest = after.strip_prefix(',')?;
            let trimmed = rest.trim_start_matches([' ', '\t']);
            let remaining = if trimmed.starts_with('#') {
                rest
            } else {
                trimmed
            };
            return Some(Span::between_offsets_saturating(
                before.len(),
                source.len() - remaining.len(),
            ));
        }
        ItemRemoval::BlockLine => {}
    }
    let before_dash = before.trim_end_matches([' ', '\t']).strip_suffix('-')?;
    let line_start = before_dash.rfind('\n').map_or(0, |index| index + 1);
    if !before_dash[line_start..].trim_ascii().is_empty() {
        return None;
    }
    let rest = after
        .strip_prefix("\r\n")
        .or_else(|| after.strip_prefix('\n'));
    let (start, remaining) = match rest {
        Some(rest) => (line_start, rest),
        None if after.is_empty() => (line_start, after),
        None if after.starts_with('#') => (before_dash.len(), after),
        None => return None,
    };
    Some(Span::between_offsets_saturating(
        start,
        source.len() - remaining.len(),
    ))
}
