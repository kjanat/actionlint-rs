use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata, ScopeOwner,
};
use actionlint_rule_analysis::subjects::{BlockView, DefaultsBlock};
use actionlint_source_text::Span;
use actionlint_workflow_documents::lowering::LoweringProblemKind;
use actionlint_workflow_documents::model::{Defaults, Templated};

pub struct EmptyDefaults;

pub const DEFAULTS_WITHOUT_SETTING: RuleCode =
    RuleCode::new("defaults-without-setting", Severity::Warning).reporting_text_without_effect();

impl Rule for EmptyDefaults {
    type Subject = DefaultsBlock;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "empty-defaults",
        "Report defaults blocks that set neither a shell nor a working directory",
        &[&DEFAULTS_WITHOUT_SETTING],
    );

    fn check<'project>(
        &self,
        subject: &BlockView<'project, Defaults>,
        context: &RuleContext<'project, DefaultsBlock>,
        report: &mut Reporter,
    ) {
        let Some(run) = &subject.block.run else {
            return;
        };
        let sets_nothing = match run {
            Templated::Literal(run) => {
                run.value.shell.is_none()
                    && run.value.working_directory.is_none()
                    && !holds_an_unknown_key(context, run.span)
            }
            Templated::SingleExpression(_) | Templated::Interpolated(_) => false,
        };
        if sets_nothing && !clears_run_defaults_of_the_workflow(context.scope().owner) {
            report.report(
                &DEFAULTS_WITHOUT_SETTING,
                subject.block.span,
                "defaults sets neither run.shell nor run.working-directory, so it has no effect",
            );
        }
    }
}

/// A job `defaults.run: {}` clears the run defaults of the workflow. GitHub ran a step of such a
/// job under `bash -e {0}` in a workflow with `defaults.run.shell: sh`.
///
/// - [run 51735185065][empty-run]
///
/// [empty-run]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185065
fn clears_run_defaults_of_the_workflow(owner: ScopeOwner<'_>) -> bool {
    let ScopeOwner::Job { workflow, .. } = owner else {
        return false;
    };
    match workflow
        .defaults
        .as_ref()
        .and_then(|defaults| defaults.run.as_ref())
    {
        Some(Templated::Literal(run)) => {
            run.value.shell.is_some() || run.value.working_directory.is_some()
        }
        Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => true,
        None => false,
    }
}

fn holds_an_unknown_key(context: &RuleContext<'_, DefaultsBlock>, run: Span) -> bool {
    context
        .scope()
        .document
        .problems()
        .lowering_problems
        .iter()
        .any(|problem| {
            matches!(problem.kind, LoweringProblemKind::UnknownKey { .. })
                && run.contains_span(problem.span)
        })
}
