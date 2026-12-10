use crate::github_probe_runs;
use crate::pinned_sources;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{ConstantValue, evaluate_constant};
use actionlint_github_runner_compatibility::LooseJsonValue;
use actionlint_rule_api::{
    BlockView, ConcurrencyBlock, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, RunEffectEvidence,
};
use actionlint_source_text::Span;
use actionlint_workflow_model::{
    Concurrency, ConcurrencyConfiguration, ConcurrencyQueue, EmbeddedExpression, Templated,
};

pub struct ConcurrencyGroup;

pub const MISSING_CONCURRENCY_GROUP: RuleCode = RuleCode {
    name: "missing-concurrency-group",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs",
            681,
        ),
    ),
};

pub const CONCURRENCY_GROUP_TOO_LONG: RuleCode = RuleCode {
    name: "concurrency-group-too-long",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs",
            686,
        ),
    ),
};

/// GitHub rejects `queue: max` together with `cancel-in-progress: true`.
///
/// - `queue: max` with `cancel-in-progress: true`: GitHub rejected the workflow file at load
///   ([probe file][concurrency-queue-max-with-cancel-in-progress],
///   [run][concurrency-queue-max-with-cancel-in-progress-run])
///
/// [concurrency-queue-max-with-cancel-in-progress]: https://github.com/kjanat/actionlint-rs/blob/d5f3e0df18c13c7219f7bcbe649f7ab223dd0c2e/.github/workflows/probe-concurrency-queue-max-with-cancel-in-progress.yml
/// [concurrency-queue-max-with-cancel-in-progress-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48078557610
pub const QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS: RuleCode = RuleCode {
    name: "queue-maximum-with-cancel-in-progress",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_PROBE],
        },
    ),
};

/// GitHub loads a workflow whose expression gives `queue: max` together with
/// `cancel-in-progress: true`, and fails the run at startup before any job.
///
/// - `cancel-in-progress: ${{ true }}` next to `queue: max`: the run failed at startup
///   ([probe file][cancel-from-an-expression], [run][cancel-from-an-expression-run])
/// - the whole `concurrency` value as one expression: the run failed at startup
///   ([probe file][whole-expression], [run][whole-expression-run])
/// - `cancel-in-progress: ${{ false }}` next to `queue: max`: the workflow ran
///   ([probe file][control], [run][control-run])
///
/// [cancel-from-an-expression]: https://github.com/kjanat/action-ref-lab/blob/2eeb8588d813b2be2c6f5f9739b17518d2415844/.github/workflows/probe-cancel-in-progress-true-from-an-expression-with-queue-max.yml
/// [cancel-from-an-expression-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48323965210
/// [whole-expression]: https://github.com/kjanat/action-ref-lab/blob/2eeb8588d813b2be2c6f5f9739b17518d2415844/.github/workflows/probe-whole-concurrency-expression-with-queue-max-and-cancel-in-progress-true.yml
/// [whole-expression-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48323965175
/// [control]: https://github.com/kjanat/action-ref-lab/blob/2eeb8588d813b2be2c6f5f9739b17518d2415844/.github/workflows/probe-control-cancel-in-progress-false-from-an-expression-with-queue-max.yml
/// [control-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48323965177
pub const QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS_IN_EXPRESSION: RuleCode = RuleCode {
    name: "queue-maximum-with-cancel-in-progress-in-expression",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::CANCEL_IN_PROGRESS_TRUE_FROM_AN_EXPRESSION_WITH_QUEUE_MAX_PROBE,
                github_probe_runs::WHOLE_CONCURRENCY_EXPRESSION_WITH_QUEUE_MAX_AND_CANCEL_IN_PROGRESS_TRUE_PROBE,
            ],
        },
    ),
};

const MAXIMUM_GROUP_LENGTH: usize = 400;

impl Rule for ConcurrencyGroup {
    type Subject = ConcurrencyBlock;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "concurrency-group",
        description: "Require a concurrency group name of at most 400 characters",
        codes: &[
            &MISSING_CONCURRENCY_GROUP,
            &CONCURRENCY_GROUP_TOO_LONG,
            &QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS,
            &QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS_IN_EXPRESSION,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &BlockView<'project, Concurrency>,
        _context: &RuleContext<'project, ConcurrencyBlock>,
        report: &mut Reporter,
    ) {
        // The runner schema requires `group` in `concurrency-mapping`, so syntax-check reports a
        // mapping without one.
        //
        // - [`workflow-v1.0.json`, line 2298][concurrency-group-required]
        //
        // [concurrency-group-required]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/workflow-v1.0.json#L2298
        let group = match subject.block {
            Concurrency::Group(group) => {
                if let Templated::SingleExpression(expression) = group {
                    check_whole_expression_queue_with_cancel_in_progress(expression, report);
                }
                group
            }
            Concurrency::Configured(configuration) => {
                check_queue_with_cancel_in_progress(configuration, report);
                match &configuration.group {
                    Some(group) => group,
                    None => return,
                }
            }
        };
        let Templated::Literal(group) = group else {
            return;
        };
        // `ConvertToConcurrency` in the runner rejects an empty group and one longer than 400
        // characters.
        //
        // - empty group: [`WorkflowTemplateConverter.cs`, line 679][concurrency-group-empty]
        // - longer than 400 characters:
        //   [`WorkflowTemplateConverter.cs`, line 684][concurrency-group-too-long]
        //
        // [concurrency-group-empty]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L679
        // [concurrency-group-too-long]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L684
        let length = group.value.encode_utf16().count();
        if group.value.is_empty() {
            report.report(
                &MISSING_CONCURRENCY_GROUP,
                group.span,
                "concurrency group is empty, and GitHub Actions fails the run without a group",
            );
        } else if length > MAXIMUM_GROUP_LENGTH {
            report.report(
                &CONCURRENCY_GROUP_TOO_LONG,
                group.span,
                format!(
                    "concurrency group is {length} characters long, and GitHub Actions accepts at most {MAXIMUM_GROUP_LENGTH}"
                ),
            );
        }
    }
}

/// Where a `queue` or `cancel-in-progress` setting takes its value from.
enum SettingSource {
    Written(Span),
    Expression(Span),
}

fn check_queue_with_cancel_in_progress(
    configuration: &ConcurrencyConfiguration,
    report: &mut Reporter,
) {
    let (Some(queue), Some(cancel_in_progress)) =
        (&configuration.queue, &configuration.cancel_in_progress)
    else {
        return;
    };
    let (Some(queue), Some(cancel_in_progress)) = (
        queue_maximum_source(queue),
        cancel_in_progress_true_source(cancel_in_progress),
    ) else {
        return;
    };
    match (queue, cancel_in_progress) {
        (SettingSource::Written(_), SettingSource::Written(span)) => report.report(
            &QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS,
            span,
            "concurrency sets queue: max together with cancel-in-progress: true, and GitHub Actions rejects the two together",
        ),
        (SettingSource::Written(_) | SettingSource::Expression(_), SettingSource::Expression(span))
        | (SettingSource::Expression(span), SettingSource::Written(_)) => {
            report_queue_maximum_with_cancel_in_progress_in_expression(span, report);
        }
    }
}

fn queue_maximum_source(queue: &Templated<ConcurrencyQueue>) -> Option<SettingSource> {
    match queue {
        Templated::Literal(queue) => {
            (queue.value == ConcurrencyQueue::Maximum).then_some(SettingSource::Written(queue.span))
        }
        Templated::SingleExpression(expression) => matches!(
            evaluate_constant(&expression.expression),
            ConstantValue::Known(LooseJsonValue::String(text)) if text == "max"
        )
        .then_some(SettingSource::Expression(expression.delimited_span)),
        Templated::Interpolated(_) => None,
    }
}

fn cancel_in_progress_true_source(cancel_in_progress: &Templated<bool>) -> Option<SettingSource> {
    match cancel_in_progress {
        Templated::Literal(cancel_in_progress) => cancel_in_progress
            .value
            .then_some(SettingSource::Written(cancel_in_progress.span)),
        Templated::SingleExpression(expression) => matches!(
            evaluate_constant(&expression.expression),
            ConstantValue::Known(LooseJsonValue::Boolean(true))
        )
        .then_some(SettingSource::Expression(expression.delimited_span)),
        Templated::Interpolated(_) => None,
    }
}

fn check_whole_expression_queue_with_cancel_in_progress(
    expression: &EmbeddedExpression,
    report: &mut Reporter,
) {
    let ConstantValue::Known(LooseJsonValue::Object(properties)) =
        evaluate_constant(&expression.expression)
    else {
        return;
    };
    let queue_is_maximum = matches!(
        properties.get("queue"),
        Some(LooseJsonValue::String(text)) if text == "max"
    );
    let cancels_in_progress = matches!(
        properties.get("cancel-in-progress"),
        Some(LooseJsonValue::Boolean(true))
    );
    if queue_is_maximum && cancels_in_progress {
        report_queue_maximum_with_cancel_in_progress_in_expression(
            expression.delimited_span,
            report,
        );
    }
}

fn report_queue_maximum_with_cancel_in_progress_in_expression(span: Span, report: &mut Reporter) {
    report.report(
        &QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS_IN_EXPRESSION,
        span,
        DiagnosticWording::stating(
            "concurrency sets queue: max together with cancel-in-progress: true through an expression, and GitHub fails the run at startup",
        )
        .with_help("remove cancel-in-progress or use queue: single"),
    );
}
