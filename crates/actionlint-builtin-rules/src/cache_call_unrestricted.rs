use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata, ScopeOwner,
};
use actionlint_rule_analysis::subjects::{ReusableWorkflowCall, ReusableWorkflowCallView};
use actionlint_workflow_documents::model::UsesReference;

use crate::expression_rule_support::quoted_list;
use crate::trigger_trust::{condition_restricts_the_job, low_trust_event_names};

pub struct CacheCallUnrestricted;

pub const REUSABLE_WORKFLOW_CALL_WITHOUT_CACHE_MODE: RuleCode = RuleCode::new(
    "reusable-workflow-call-without-cache-mode",
    Severity::Warning,
);

impl Rule for CacheCallUnrestricted {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "cache-call-unrestricted",
        "Report reusable workflow calls without a cache-mode in workflows that low-trust events start",
        &[&REUSABLE_WORKFLOW_CALL_WITHOUT_CACHE_MODE],
    );

    /// A called workflow can request cache writes unless the caller limits them:
    /// <https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#cache-access-for-low-trust-workflow-triggers>
    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        let ScopeOwner::Job { workflow, .. } = context.scope().owner else {
            return;
        };
        let names_a_workflow = matches!(
            subject.uses.reference,
            UsesReference::Repository(_) | UsesReference::SelfRepository { .. }
        );
        if !names_a_workflow
            || workflow.cache_mode.is_some()
            || subject.job.cache_mode.is_some()
            || condition_restricts_the_job(subject.job)
        {
            return;
        }
        let events = low_trust_event_names(workflow);
        if events.is_empty() {
            return;
        }
        report.report(
            &REUSABLE_WORKFLOW_CALL_WITHOUT_CACHE_MODE,
            subject.uses.text.span,
            DiagnosticWording::stating(format!(
                "the call of \"{}\" sets no cache-mode, and the low-trust {} {} this workflow, so the called workflow can request cache writes",
                subject.uses.text.value,
                quoted_list(events.iter().copied()),
                if events.len() == 1 { "event starts" } else { "events start" }
            ))
            .with_help("set cache-mode: read or cache-mode: none on this job or the workflow"),
        );
    }
}
