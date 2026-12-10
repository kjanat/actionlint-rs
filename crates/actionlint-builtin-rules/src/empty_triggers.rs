use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowFile,
};
use actionlint_workflow_model::Workflow;

pub struct EmptyTriggers;

pub const WORKFLOW_WITHOUT_TRIGGERS: RuleCode = RuleCode {
    name: "workflow-without-triggers",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for EmptyTriggers {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "empty-triggers",
        description: "Report workflows whose on section names no event",
        codes: &[&WORKFLOW_WITHOUT_TRIGGERS],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        _context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        let Some(triggers) = &subject.triggers else {
            return;
        };
        if triggers.triggers.is_empty() {
            report.report(
                &WORKFLOW_WITHOUT_TRIGGERS,
                triggers.span,
                "on names no event, so nothing ever starts this workflow",
            );
        }
    }
}
