use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    BlockView, DefaultsBlock, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{Defaults, Templated};

pub struct EmptyDefaults;

pub const DEFAULTS_WITHOUT_SETTING: RuleCode = RuleCode::new(
    "defaults-without-setting",
    Severity::Warning,
    GithubRunEffect::NoEffectOnTheRun,
)
.reporting_text_without_effect();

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
        _context: &RuleContext<'project, DefaultsBlock>,
        report: &mut Reporter,
    ) {
        let Some(run) = &subject.block.run else {
            return;
        };
        let sets_something = match run {
            Templated::Literal(run) => {
                run.value.shell.is_some() || run.value.working_directory.is_some()
            }
            Templated::SingleExpression(_) | Templated::Interpolated(_) => true,
        };
        if !sets_something {
            report.report(
                &DEFAULTS_WITHOUT_SETTING,
                subject.block.span,
                "defaults sets neither run.shell nor run.working-directory, so it has no effect",
            );
        }
    }
}
