use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    BlockView, ConcurrencyBlock, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{Concurrency, Templated};

pub struct ConcurrencyGroup;

pub const MISSING_CONCURRENCY_GROUP: RuleCode = RuleCode {
    name: "missing-concurrency-group",
    default_severity: Severity::Error,
};

pub const CONCURRENCY_GROUP_TOO_LONG: RuleCode = RuleCode {
    name: "concurrency-group-too-long",
    default_severity: Severity::Error,
};

const MAXIMUM_GROUP_LENGTH: usize = 400;

impl Rule for ConcurrencyGroup {
    type Subject = ConcurrencyBlock;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "concurrency-group",
        description: "Require a concurrency group name of at most 400 characters",
        codes: &[&MISSING_CONCURRENCY_GROUP, &CONCURRENCY_GROUP_TOO_LONG],
    };

    fn check<'project>(
        &self,
        subject: &BlockView<'project, Concurrency>,
        _context: &RuleContext<'project, ConcurrencyBlock>,
        report: &mut Reporter,
    ) {
        let group = match subject.block {
            Concurrency::Group(group) => group,
            Concurrency::Configured(configuration) => match &configuration.group {
                Some(group) => group,
                None => {
                    report.report(
                        &MISSING_CONCURRENCY_GROUP,
                        configuration.span,
                        "concurrency has no group, and GitHub Actions fails the run without one",
                    );
                    return;
                }
            },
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
