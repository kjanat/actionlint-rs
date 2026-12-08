use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    BlockView, ConcurrencyBlock, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata,
};
use actionlint_workflow_model::{
    Concurrency, ConcurrencyConfiguration, ConcurrencyQueue, Templated,
};

pub struct ConcurrencyGroup;

pub const MISSING_CONCURRENCY_GROUP: RuleCode = RuleCode {
    name: "missing-concurrency-group",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

pub const CONCURRENCY_GROUP_TOO_LONG: RuleCode = RuleCode {
    name: "concurrency-group-too-long",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

// GitHub rejected queue: max together with cancel-in-progress: true in run 48078557610.
pub const QUEUE_MAXIMUM_WITH_CANCEL_IN_PROGRESS: RuleCode = RuleCode {
    name: "queue-maximum-with-cancel-in-progress",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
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
        // The schema requires group in concurrency-mapping at upstream/actions-runner src/Sdk/WorkflowParser/workflow-v1.0.json:2298, so syntax-check reports a mapping without one.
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
        // ConvertToConcurrency rejects an empty group and one longer than 400 characters at upstream/actions-runner src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs:679.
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
                format!("concurrency group is {length} characters long; GitHub Actions accepts at most {MAXIMUM_GROUP_LENGTH}"),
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
