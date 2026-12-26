use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::subjects::BlockView;
use actionlint_rule_analysis::subjects::DefaultsBlock;
use actionlint_source_text::Span;
use actionlint_workflow_documents::lowering::LoweringProblemKind;
use actionlint_workflow_documents::model::Defaults;
use actionlint_workflow_documents::model::Templated;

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
                "defaults is empty, it doesn't change anything",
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
        .lowering_problems_inside(run)
        .any(|problem| matches!(problem.kind, LoweringProblemKind::UnknownKey { .. }))
}
