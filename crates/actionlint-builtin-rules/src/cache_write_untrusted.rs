use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::subjects::BlockSite;
use actionlint_rule_analysis::subjects::BlockView;
use actionlint_rule_analysis::subjects::CacheModeDeclaration;
use actionlint_workflow_documents::model::CacheMode;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Workflow;

use crate::trigger_trust::condition_restricts_the_job;
use crate::trigger_trust::low_trust_event_names;
use crate::trigger_trust::quoted_names_with_and;

pub struct CacheWriteUntrusted;

pub const CACHE_WRITES_ON_LOW_TRUST_TRIGGER: RuleCode =
    RuleCode::new("cache-writes-on-low-trust-trigger", Severity::Warning);

impl Rule for CacheWriteUntrusted {
    type Subject = CacheModeDeclaration;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "cache-write-untrusted",
        "Report a cache-mode that grants cache writes in a workflow that low-trust events start",
        &[&CACHE_WRITES_ON_LOW_TRUST_TRIGGER],
    );

    fn check<'project>(
        &self,
        subject: &BlockView<'project, Spanned<CacheMode>>,
        context: &RuleContext<'project, CacheModeDeclaration>,
        report: &mut Reporter,
    ) {
        if !matches!(
            subject.block.value,
            CacheMode::ReadAndWrite | CacheMode::WriteOnly
        ) {
            return;
        }
        let workflow = match context.scope().owner {
            ScopeOwner::Workflow { workflow } | ScopeOwner::Job { workflow, .. } => workflow,
            ScopeOwner::DocumentFile | ScopeOwner::Steps(_) | ScopeOwner::ActionManifest { .. } => {
                return;
            }
        };
        let reaches_unguarded_job = match subject.site {
            BlockSite::Job { job } => !condition_restricts_the_job(job),
            BlockSite::Workflow => jobs(workflow)
                .any(|job| !condition_restricts_the_job(job) && job.cache_mode.is_none()),
        };
        if !reaches_unguarded_job {
            return;
        }
        let events = low_trust_event_names(workflow);
        if events.is_empty() {
            return;
        }
        report.report(
            &CACHE_WRITES_ON_LOW_TRUST_TRIGGER,
            subject.block.span,
            DiagnosticWording::stating(format!(
                "Runs triggered by {} can write to the cache. Later runs may restore those files",
                quoted_names_with_and(&events)
            ))
            .with_help(match subject.site {
                BlockSite::Workflow => "Set cache-mode: read on the workflow".to_owned(),
                BlockSite::Job { job } => {
                    format!("Set cache-mode: read on job \"{}\"", job.id.value)
                }
            }),
        );
    }
}

fn jobs(workflow: &Workflow) -> impl Iterator<Item = &Job> {
    workflow.jobs.iter().flat_map(|jobs| &jobs.jobs)
}
