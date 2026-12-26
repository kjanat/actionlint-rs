use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::subjects::ReusableWorkflowCall;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallView;
use actionlint_workflow_documents::model::UsesReference;

use crate::trigger_trust::condition_restricts_the_job;
use crate::trigger_trust::low_trust_event_names;
use crate::trigger_trust::quoted_names_with_and;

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
                "Runs triggered by {} can write to the cache through \"{}\". Later runs may restore those files",
                quoted_names_with_and(&events),
                subject.uses.text.value
            ))
            .with_help(format!(
                "Set cache-mode: read on job \"{}\"",
                subject.job.id.value
            )),
        );
    }
}
