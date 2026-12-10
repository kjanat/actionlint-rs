use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_project_model::{ReferenceUnavailability, UnavailableReference, UsesSiteId};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, UsesReference,
    UsesReferenceSite, UsesReferenceView,
};

pub struct UnreadableLocalFile;

pub const LOCAL_ACTION_UNREADABLE: RuleCode = RuleCode {
    name: "local-action-unreadable",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const LOCAL_WORKFLOW_UNREADABLE: RuleCode = RuleCode {
    name: "local-workflow-unreadable",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for UnreadableLocalFile {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "unreadable-local-file",
        description: "Report local actions and reusable workflows whose files the check cannot read",
        codes: &[&LOCAL_ACTION_UNREADABLE, &LOCAL_WORKFLOW_UNREADABLE],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &UsesReferenceView<'project>,
        context: &RuleContext<'project, UsesReference>,
        report: &mut Reporter,
    ) {
        let document = context.scope().document.id();
        let (code, kind, site) = match subject.site {
            UsesReferenceSite::Step { .. } => (
                &LOCAL_ACTION_UNREADABLE,
                "local action",
                UsesSiteId::step(document, subject.specification),
            ),
            UsesReferenceSite::ReusableWorkflowCall { .. } => (
                &LOCAL_WORKFLOW_UNREADABLE,
                "local reusable workflow",
                UsesSiteId::job(document, subject.specification),
            ),
        };
        let Some(UnavailableReference {
            reason: ReferenceUnavailability::LocalFileUnreadable { detail },
            ..
        }) = context.project().unavailable_reference(site)
        else {
            return;
        };
        let text = &subject.specification.text;
        report.report(
            code,
            text.span,
            DiagnosticWording::stating(format!(
                "the check could not read {kind} \"{}\": {detail}",
                text.value
            ))
            .with_help("make the file readable as UTF-8 text, then check again"),
        );
    }
}
