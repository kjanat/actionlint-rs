use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    BlockView, DefaultsBlock, GithubRunEffect, ReportedTextTag, Reporter, Rule, RuleCode,
    RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{Defaults, Templated};

pub struct EmptyDefaults;

pub const DEFAULTS_WITHOUT_SETTING: RuleCode = RuleCode {
    name: "defaults-without-setting",
    default_severity: Severity::Warning,
    reported_text_tags: &[ReportedTextTag::UnusedOrIgnored],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for EmptyDefaults {
    type Subject = DefaultsBlock;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "empty-defaults",
        description: "Report defaults blocks that set neither a shell nor a working directory",
        codes: &[&DEFAULTS_WITHOUT_SETTING],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &BlockView<'project, Defaults>,
        _context: &RuleContext<'project, DefaultsBlock>,
        report: &mut Reporter,
    ) {
        let sets_something = match &subject.block.run {
            None => false,
            Some(Templated::Literal(run)) => {
                run.value.shell.is_some() || run.value.working_directory.is_some()
            }
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => true,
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
