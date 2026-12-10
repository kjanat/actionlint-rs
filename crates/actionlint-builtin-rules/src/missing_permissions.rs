use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Job, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, ScopeOwner,
};
use actionlint_workflow_model::{Job as JobDeclaration, TriggerEvent, TriggerEventName};

pub struct MissingPermissions;

pub const JOB_WITHOUT_PERMISSIONS: RuleCode = RuleCode {
    name: "job-without-permissions",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for MissingPermissions {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "missing-permissions",
        description: "Report jobs whose token permissions neither the job nor the workflow declares",
        codes: &[&JOB_WITHOUT_PERMISSIONS],
        code_families: &[],
    };

    /// Without a declaration the token gets the repository's default permissions:
    /// <https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#permissions>
    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let ScopeOwner::Job { workflow, .. } = context.scope().owner else {
            return;
        };
        if workflow.permissions.is_some() || subject.permissions.is_some() {
            return;
        }
        let started_by_an_event = workflow
            .triggers
            .iter()
            .flat_map(|triggers| &triggers.triggers)
            .any(|trigger| {
                trigger.event.value != TriggerEventName::Known(TriggerEvent::WorkflowCall)
            });
        if !started_by_an_event {
            return;
        }
        report.report(
            &JOB_WITHOUT_PERMISSIONS,
            subject.id.span,
            DiagnosticWording::stating(format!(
                "job \"{}\" does not declare token permissions, so the token gets the repository default",
                subject.id.value
            ))
            .with_help(
                "add permissions to this job or the workflow, or use permissions: {} to grant none",
            ),
        );
    }
}
