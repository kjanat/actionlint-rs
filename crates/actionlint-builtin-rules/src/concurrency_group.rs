use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_rule_analysis::rule_interface::GithubReading;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::BlockView;
use actionlint_rule_analysis::subjects::ConcurrencyBlock;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::Concurrency;
use actionlint_workflow_documents::model::ConcurrencyConfiguration;
use actionlint_workflow_documents::model::ConcurrencyQueue;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::Templated;

pub struct ConcurrencyGroup;

pub const MISSING_CONCURRENCY_GROUP: RuleCode =
    RuleCode::new("missing-concurrency-group", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const CONCURRENCY_GROUP_TOO_LONG: RuleCode =
    RuleCode::new("concurrency-group-too-long", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// GitHub rejects `queue: max` together with `cancel-in-progress: true` at load. It loads a
/// workflow whose expression gives that pair, and fails the run at startup before any job.
///
/// ```yaml
/// concurrency:
///   group: probe-cancel-in-progress-from-an-expression
///   queue: max
///   cancel-in-progress: ${{ true }}
/// ```
///
/// The run failed at startup, and so did a run whose whole `concurrency` value was one expression.
/// With `cancel-in-progress: ${{ false }}` the workflow ran.
pub const QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS: RuleCode =
    RuleCode::new("queue-maximum-with-cancel-in-progress", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

const MAXIMUM_GROUP_LENGTH: usize = 400;

impl Rule for ConcurrencyGroup {
    type Subject = ConcurrencyBlock;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "concurrency-group",
        "Require a concurrency group name of at most 400 characters",
        &[
            &MISSING_CONCURRENCY_GROUP,
            &CONCURRENCY_GROUP_TOO_LONG,
            &QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS,
        ],
    );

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
                "concurrency group is empty, it needs a name",
            );
        } else if length > MAXIMUM_GROUP_LENGTH {
            report.report(
                &CONCURRENCY_GROUP_TOO_LONG,
                group.span,
                format!(
                    "concurrency group has {length} characters, the maximum is {MAXIMUM_GROUP_LENGTH}"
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
        (SettingSource::Written(span), SettingSource::Written(_)) => report.report(
            &QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS,
            span,
            "queue: max and cancel-in-progress: true can't be used together",
        ),
        (
            SettingSource::Written(_) | SettingSource::Expression(_),
            SettingSource::Expression(span),
        )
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
            ConstantValue::Known(RunnerExpressionValue::String(text)) if text == "max"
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
            ConstantValue::Known(RunnerExpressionValue::Boolean(true))
        )
        .then_some(SettingSource::Expression(expression.delimited_span)),
        Templated::Interpolated(_) => None,
    }
}

fn check_whole_expression_queue_with_cancel_in_progress(
    expression: &EmbeddedExpression,
    report: &mut Reporter,
) {
    let ConstantValue::Known(RunnerExpressionValue::Object(properties)) =
        evaluate_constant(&expression.expression)
    else {
        return;
    };
    let queue_is_maximum = matches!(
        properties.get("queue"),
        Some(RunnerExpressionValue::String(text)) if text == "max"
    );
    let cancels_in_progress = matches!(
        properties.get("cancel-in-progress"),
        Some(RunnerExpressionValue::Boolean(true))
    );
    if queue_is_maximum && cancels_in_progress {
        report_queue_maximum_with_cancel_in_progress_in_expression(
            expression.delimited_span,
            report,
        );
    }
}

fn report_queue_maximum_with_cancel_in_progress_in_expression(span: Span, report: &mut Reporter) {
    report.report_github_reading(
        &QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS,
        span,
        GithubReading::Rejected(GithubRejection::WhereGithubEvaluatesThePlace),
        DiagnosticWording::stating(
            "this expression combines queue: max with cancel-in-progress: true",
        ),
    );
}
