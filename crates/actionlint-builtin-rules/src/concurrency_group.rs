use crate::github_probe_runs;
use crate::pinned_sources;
use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    BlockView, ConcurrencyBlock, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, RunEffectEvidence,
};
use actionlint_workflow_model::{
    Concurrency, ConcurrencyConfiguration, ConcurrencyQueue, Templated,
};

pub struct ConcurrencyGroup;

pub const MISSING_CONCURRENCY_GROUP: RuleCode = RuleCode {
    name: "missing-concurrency-group",
    default_severity: Severity::Error,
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
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_PROBE],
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
        ],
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
            Concurrency::Group(group) => group,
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

fn check_queue_with_cancel_in_progress(
    configuration: &ConcurrencyConfiguration,
    report: &mut Reporter,
) {
    let (Some(Templated::Literal(queue)), Some(Templated::Literal(cancel_in_progress))) =
        (&configuration.queue, &configuration.cancel_in_progress)
    else {
        return;
    };
    if queue.value == ConcurrencyQueue::Maximum && cancel_in_progress.value {
        report.report(
            &QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS,
            cancel_in_progress.span,
            "concurrency sets queue: max together with cancel-in-progress: true, and GitHub Actions rejects the two together",
        );
    }
}
