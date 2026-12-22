use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_syntax::{Expression, ExpressionKind};
use actionlint_expression_types::{ConstantValue, evaluate_constant};
use actionlint_github_runner_compatibility::{LooseJsonValue, is_truthy};
use actionlint_rule_api::{Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowFile};
use actionlint_workflow_model::{
    Concurrency, Condition, EmbeddedExpression, InterpolatedSegment, Job, RawValue, RunnerHosting,
    RunnerOperatingSystem, ScheduledJobRunner, StaticCondition, TRIGGER_EVENT_NAMES, Templated,
    TemplatedMappingEntry, Trigger, TriggerConfiguration, TriggerEvent, TriggerEventName, Workflow,
    raw_values_equal, scheduled_runners_of_job, static_condition,
};

pub struct ExcessiveMacOsRunnerUsage {
    pub limit: MacOsJobsPerMatrixLimit,
}

/// The default is the concurrent macOS job limit of the GitHub Free, Pro and Team plans, as in the
/// Go implementation.
///
/// - [`excessive_macos_runner_usage.go`, lines 11 to 13][default-limit]
///
/// [default-limit]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/excessive_macos_runner_usage.go#L11-L13
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MacOsJobsPerMatrixLimit(usize);

impl MacOsJobsPerMatrixLimit {
    pub const DEFAULT: Self = Self(5);

    pub fn new(jobs: usize) -> Option<Self> {
        (jobs >= 1).then_some(Self(jobs))
    }

    pub fn jobs(self) -> usize {
        self.0
    }
}

impl Default for MacOsJobsPerMatrixLimit {
    fn default() -> Self {
        Self::DEFAULT
    }
}

pub const SUPERSEDED_PULL_REQUEST_RUNS: RuleCode =
    RuleCode::new("superseded-pull-request-runs", Severity::Warning);

pub const MATRIX_ABOVE_MACOS_JOB_LIMIT: RuleCode =
    RuleCode::new("matrix-above-macos-job-limit", Severity::Error);

const PULL_REQUEST_CONCURRENCY_GROUP: &str =
    "${{ github.workflow }}-${{ github.event.pull_request.number || github.ref }}";

const RUN_IDENTIFIER_MARKER: &str = "ACTIONLINT_RUN_IDENTIFIER";

impl Rule for ExcessiveMacOsRunnerUsage {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "excessive-macos-runner-usage",
        "Report workflows that can occupy more GitHub-hosted macOS runners than their results need",
        &[&SUPERSEDED_PULL_REQUEST_RUNS, &MATRIX_ABOVE_MACOS_JOB_LIMIT],
    )
    .disabled_until_the_configuration_enables_it();

    /// Ported from `ExcessiveMacOSRunnerUsage` of the Go implementation.
    ///
    /// - [`excessive-macos-runner-usage.go`, lines 79 to 97][go-rule]
    ///
    /// [go-rule]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/conventions/excessive-macos-runner-usage.go#L79-L97
    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        _context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        let workflow = *subject;
        let jobs = mac_os_jobs(workflow);
        for trigger in pull_request_update_triggers(workflow) {
            report_superseded_pull_request_runs(workflow, trigger, &jobs, report);
        }
        let triggers = trigger_names(workflow);
        for candidate in &jobs {
            report_matrix_above_limit(candidate, &triggers, self.limit, report);
        }
    }
}

struct MacOsJob<'project> {
    job: &'project Job,
    runners: Vec<ScheduledJobRunner<'project>>,
}

fn mac_os_jobs(workflow: &Workflow) -> Vec<MacOsJob<'_>> {
    workflow
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .filter_map(|job| {
            let runners: Vec<ScheduledJobRunner<'_>> = scheduled_runners_of_job(job)?
                .into_iter()
                .filter(|runner| {
                    runner.operating_system() == RunnerOperatingSystem::MacOs
                        && runner.hosting() == RunnerHosting::GitHubHosted
                })
                .collect();
            (!runners.is_empty()).then_some(MacOsJob { job, runners })
        })
        .collect()
}

fn event_name(trigger: &Trigger) -> &str {
    match &trigger.event.value {
        TriggerEventName::Known(event) => TRIGGER_EVENT_NAMES
            .iter()
            .find(|(known, _)| known == event)
            .map_or("", |(_, name)| name),
        TriggerEventName::Unrecognized(name) => name,
    }
}

fn trigger_names(workflow: &Workflow) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for trigger in workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
    {
        let name = event_name(trigger);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// `pull_request` and `pull_request_target` start a run for a new commit through the
/// `synchronize` activity type, which their default activity types include.
///
/// - [default activity types][default-activity-types]
///
/// [default-activity-types]: https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#pull_request
fn pull_request_update_triggers(workflow: &Workflow) -> Vec<&Trigger> {
    workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .filter(|trigger| {
            matches!(
                trigger.event.value,
                TriggerEventName::Known(
                    TriggerEvent::PullRequest | TriggerEvent::PullRequestTarget
                )
            )
        })
        .filter(|trigger| match &trigger.configuration {
            TriggerConfiguration::Webhook(configuration) => {
                configuration.activity_types.as_ref().is_none_or(|types| {
                    types.types.is_empty()
                        || types
                            .types
                            .iter()
                            .any(|entry| entry.text.value == "synchronize")
                })
            }
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowCall(_)
            | TriggerConfiguration::WorkflowDispatch(_)
            | TriggerConfiguration::RepositoryDispatch(_) => true,
        })
        .collect()
}

fn report_superseded_pull_request_runs(
    workflow: &Workflow,
    trigger: &Trigger,
    jobs: &[MacOsJob<'_>],
    report: &mut Reporter,
) {
    let event = event_name(trigger);
    if may_cancel_in_progress(workflow.concurrency.as_ref(), event) {
        return;
    }
    let total: usize = jobs
        .iter()
        .filter(|candidate| {
            !may_cancel_in_progress(candidate.job.concurrency.as_ref(), event)
                && always_runs(candidate.job)
        })
        .map(|candidate| candidate.runners.len())
        .sum();
    if total < 2 {
        return;
    }
    report.report(
        &SUPERSEDED_PULL_REQUEST_RUNS,
        trigger.event.span,
        DiagnosticWording::stating(format!(
            "a new commit on a pull request starts another \"{event}\" run, and the superseded run keeps {total} macOS jobs running"
        ))
        .with_help(format!(
            "add workflow-level concurrency with group {PULL_REQUEST_CONCURRENCY_GROUP} and cancel-in-progress: true"
        )),
    );
}

fn report_matrix_above_limit(
    candidate: &MacOsJob<'_>,
    triggers: &[&str],
    limit: MacOsJobsPerMatrixLimit,
    report: &mut Reporter,
) {
    let job = candidate.job;
    let reachable = reachable_events(job, triggers);
    if candidate.runners.len() <= limit.jobs() || reachable.is_empty() || never_runs(job) {
        return;
    }
    let span = match &job.strategy {
        Some(Templated::Literal(strategy)) => strategy.value.matrix_key.unwrap_or(strategy.span),
        Some(strategy) => strategy.span(),
        None => job.id.span,
    };
    let quoted: Vec<String> = reachable
        .iter()
        .map(|event| format!("\"{event}\""))
        .collect();
    report.report(
        &MATRIX_ABOVE_MACOS_JOB_LIMIT,
        span,
        DiagnosticWording::stating(format!(
            "job \"{}\" starts {} macOS jobs in each {} run, above the max-macos-jobs-per-matrix limit of {}",
            job.id.value,
            candidate.runners.len(),
            quoted.join(" or "),
            limit.jobs()
        ))
        .with_help(format!(
            "{}, so remove macOS combinations with exclude or shorter axes, or raise max-macos-jobs-per-matrix",
            responsible_axes(candidate)
        )),
    );
}

/// The axes follow `responsibleAxes` in the Go implementation, in the name order of its matrix
/// resolution.
///
/// - [`excessive-macos-runner-usage.go`, lines 202 to 224][responsible-axes]
/// - [`resolution.go`, line 358][axis-order]
///
/// [responsible-axes]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/conventions/excessive-macos-runner-usage.go#L202-L224
/// [axis-order]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/workflows/matrix/resolution.go#L358
fn responsible_axes(candidate: &MacOsJob<'_>) -> String {
    let mut axis_names: Vec<String> = match &candidate.job.strategy {
        Some(Templated::Literal(strategy)) => match &strategy.value.matrix {
            Some(Templated::Literal(matrix)) => matrix
                .value
                .axes
                .iter()
                .filter_map(|entry| match entry {
                    TemplatedMappingEntry::Named { name, .. } => {
                        Some(name.value.to_ascii_lowercase())
                    }
                    TemplatedMappingEntry::ComputedName { .. }
                    | TemplatedMappingEntry::Inserted { .. } => None,
                })
                .collect(),
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) | None => Vec::new(),
        },
        Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) | None => Vec::new(),
    };
    axis_names.sort();
    let axes: Vec<String> = axis_names
        .iter()
        .filter_map(|axis| {
            let mut distinct: Vec<&RawValue> = Vec::new();
            for runner in &candidate.runners {
                let Some((_, value)) = runner
                    .matrix_combination
                    .iter()
                    .find(|(name, _)| name == axis)
                else {
                    continue;
                };
                if !distinct.iter().any(|seen| raw_values_equal(seen, value)) {
                    distinct.push(value);
                }
            }
            (distinct.len() > 1).then(|| format!("\"{axis}\" ({} values)", distinct.len()))
        })
        .collect();
    match axes.as_slice() {
        [] => "matrix include entries produce them".to_owned(),
        [axis] => format!("matrix axis {axis} produces them"),
        [earlier @ .., last] => {
            format!("matrix axes {} and {last} produce them", earlier.join(", "))
        }
    }
}

fn always_runs(job: &Job) -> bool {
    job_condition_value(job, None) == Some(true)
}

fn never_runs(job: &Job) -> bool {
    job_condition_value(job, None) == Some(false)
}

/// An event reaches a job unless its `if` is false for that `github.event_name`, as in
/// `ReachableEvents` of the Go implementation.
///
/// - [`events.go`, lines 12 to 33][reachable-events]
///
/// [reachable-events]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/workflows/conditions/events.go#L12-L33
fn reachable_events<'name>(job: &Job, triggers: &[&'name str]) -> Vec<&'name str> {
    triggers
        .iter()
        .copied()
        .filter(|event| job_condition_value(job, Some(event)) != Some(false))
        .collect()
}

fn job_condition_value(job: &Job, event: Option<&str>) -> Option<bool> {
    let expression = match static_condition(job.condition.as_ref()) {
        StaticCondition::Absent | StaticCondition::ConstantTrue => return Some(true),
        StaticCondition::ConstantFalse => return Some(false),
        StaticCondition::DependsOnRuntime => match job.condition.as_ref()? {
            Condition::Implicit(expression)
            | Condition::Templated(Templated::SingleExpression(expression)) => expression,
            Condition::Templated(Templated::Literal(_) | Templated::Interpolated(_))
            | Condition::Empty { .. } => return None,
        },
    };
    let evaluated = evaluate_constant(&substituted(&expression.expression, &|path| match path {
        ["github", "event_name"] => event.map(str::to_owned),
        [..] => None,
    }));
    match evaluated {
        ConstantValue::Known(value) => Some(is_truthy(&value)),
        ConstantValue::DependsOnRuntime => None,
    }
}

/// The checks follow `mayCancelInProgress` and `groupIsPerRun` in the Go implementation.
///
/// - [`excessive-macos-runner-usage.go`, lines 226 to 282][may-cancel-in-progress]
///
/// [may-cancel-in-progress]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/conventions/excessive-macos-runner-usage.go#L226-L282
fn may_cancel_in_progress(concurrency: Option<&Concurrency>, event: &str) -> bool {
    match concurrency {
        None | Some(Concurrency::Group(Templated::Literal(_) | Templated::Interpolated(_))) => {
            false
        }
        Some(Concurrency::Group(Templated::SingleExpression(expression))) => {
            match evaluate_for_run(&expression.expression, event, None) {
                ConstantValue::Known(LooseJsonValue::Object(mapping)) => {
                    mapping.get("cancel-in-progress") == Some(&LooseJsonValue::Boolean(true))
                }
                ConstantValue::Known(_) => false,
                ConstantValue::DependsOnRuntime => {
                    !mapping_has_per_run_group(&expression.expression, event)
                }
            }
        }
        Some(Concurrency::Configured(configuration)) => {
            let per_run = || {
                configuration
                    .group
                    .as_ref()
                    .is_some_and(|group| group_is_per_run(group, event))
            };
            match &configuration.cancel_in_progress {
                None => false,
                Some(Templated::Literal(cancel)) => cancel.value && !per_run(),
                Some(Templated::SingleExpression(expression)) => {
                    match evaluate_for_run(&expression.expression, event, None) {
                        ConstantValue::Known(value) => {
                            value == LooseJsonValue::Boolean(true) && !per_run()
                        }
                        ConstantValue::DependsOnRuntime => true,
                    }
                }
                Some(Templated::Interpolated(_)) => true,
            }
        }
    }
}

fn group_is_per_run(group: &Templated<String>, event: &str) -> bool {
    let expressions: Vec<&EmbeddedExpression> = match group {
        Templated::Literal(_) => return false,
        Templated::SingleExpression(expression) => vec![expression],
        Templated::Interpolated(interpolated) => interpolated
            .segments
            .iter()
            .filter_map(|segment| match segment {
                InterpolatedSegment::Expression(expression) => Some(expression),
                InterpolatedSegment::Text(_) => None,
            })
            .collect(),
    };
    let mut found = false;
    for expression in expressions {
        if is_run_identifier(&expression.expression) {
            if found {
                return false;
            }
            found = true;
            continue;
        }
        let known = matches!(
            evaluate_for_run(&expression.expression, event, None),
            ConstantValue::Known(_)
        );
        if !known && !reference_path_is(&expression.expression, &["github", "workflow"]) {
            return false;
        }
    }
    found
}

fn is_run_identifier(expression: &Expression) -> bool {
    reference_path_is(expression, &["github", "run_id"])
        || reference_path_is(expression, &["github", "run_number"])
}

fn reference_path_is(expression: &Expression, wanted: &[&str]) -> bool {
    reference_path(expression).is_some_and(|path| path == wanted)
}

/// A `fromJSON(format('…', github.run_id))` mapping whose group holds the run identifier gives
/// each run its own group, as in `mappingHasPerRunGroup` of the Go implementation.
///
/// - [`excessive-macos-runner-usage.go`, lines 289 to 313][per-run-group]
///
/// [per-run-group]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/conventions/excessive-macos-runner-usage.go#L289-L313
fn mapping_has_per_run_group(expression: &Expression, event: &str) -> bool {
    let ExpressionKind::FunctionCall {
        function,
        arguments,
    } = &expression.kind
    else {
        return false;
    };
    let [format_call] = arguments.as_slice() else {
        return false;
    };
    let ExpressionKind::FunctionCall {
        function: format_function,
        arguments: format_arguments,
    } = &format_call.kind
    else {
        return false;
    };
    let is_format_of_a_run_identifier = matches!(
        format_arguments.as_slice(),
        [Expression { kind: ExpressionKind::StringLiteral(_), .. }, identifier]
            if is_run_identifier(identifier)
    );
    if function.case_insensitive_name() != "fromjson"
        || format_function.case_insensitive_name() != "format"
        || !is_format_of_a_run_identifier
    {
        return false;
    }
    let group_of =
        |run_identifier: &str| match evaluate_for_run(expression, event, Some(run_identifier)) {
            ConstantValue::Known(LooseJsonValue::Object(mapping)) => match mapping.get("group") {
                Some(LooseJsonValue::String(group)) => Some(group.clone()),
                Some(_) | None => None,
            },
            ConstantValue::Known(_) | ConstantValue::DependsOnRuntime => None,
        };
    let Some(group) = group_of(RUN_IDENTIFIER_MARKER) else {
        return false;
    };
    group.contains(RUN_IDENTIFIER_MARKER) && group_of("1").is_some_and(|other| other != group)
}

fn evaluate_for_run(
    expression: &Expression,
    event: &str,
    run_identifier: Option<&str>,
) -> ConstantValue {
    evaluate_constant(&substituted(expression, &|path| match path {
        ["github", "event_name"] => Some(event.to_owned()),
        ["github", "run_id" | "run_number"] => run_identifier.map(str::to_owned),
        [..] => None,
    }))
}

fn reference_path(expression: &Expression) -> Option<Vec<String>> {
    match &expression.kind {
        ExpressionKind::ContextAccess(context) => Some(vec![context.case_insensitive_name()]),
        ExpressionKind::PropertyDereference { receiver, property } => {
            let mut path = reference_path(receiver)?;
            path.push(property.case_insensitive_name());
            Some(path)
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn substituted(expression: &Expression, lookup: &dyn Fn(&[&str]) -> Option<String>) -> Expression {
    if let Some(path) = reference_path(expression) {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        if let Some(text) = lookup(&path) {
            return Expression {
                span: expression.span,
                kind: ExpressionKind::StringLiteral(text),
            };
        }
    }
    let boxed = |inner: &Expression| Box::new(substituted(inner, lookup));
    let kind = match &expression.kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            ExpressionKind::PropertyDereference {
                receiver: boxed(receiver),
                property: property.clone(),
            }
        }
        ExpressionKind::IndexAccess { operand, index } => ExpressionKind::IndexAccess {
            operand: boxed(operand),
            index: boxed(index),
        },
        ExpressionKind::ObjectFilter { receiver } => ExpressionKind::ObjectFilter {
            receiver: boxed(receiver),
        },
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => ExpressionKind::FunctionCall {
            function: function.clone(),
            arguments: arguments
                .iter()
                .map(|argument| substituted(argument, lookup))
                .collect(),
        },
        ExpressionKind::LogicalNot { operand } => ExpressionKind::LogicalNot {
            operand: boxed(operand),
        },
        ExpressionKind::Comparison {
            operator,
            left,
            right,
        } => ExpressionKind::Comparison {
            operator: *operator,
            left: boxed(left),
            right: boxed(right),
        },
        ExpressionKind::LogicalChain { operator, operands } => ExpressionKind::LogicalChain {
            operator: *operator,
            operands: operands
                .iter()
                .map(|operand| substituted(operand, lookup))
                .collect(),
        },
        ExpressionKind::Grouping { inner } => ExpressionKind::Grouping {
            inner: boxed(inner),
        },
        kind @ (ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::MissingAfterSyntaxError) => kind.clone(),
    };
    Expression {
        span: expression.span,
        kind,
    }
}
