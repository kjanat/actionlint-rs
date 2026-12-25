use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata, ScopeOwner,
};
use actionlint_rule_analysis::subjects::{BlockSite, BlockView, CacheModeDeclaration};
use actionlint_workflow_documents::model::{CacheMode, Job, Spanned, Workflow};

use crate::trigger_trust::{condition_restricts_the_job, low_trust_event_names};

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
                "cache-mode grants cache writes, and the low-trust {} {} this workflow, so untrusted input can poison caches that privileged workflows restore",
                events
                    .iter()
                    .map(|event| format!("\"{event}\""))
                    .collect::<Vec<_>>()
                    .join(", "),
                if events.len() == 1 { "event starts" } else { "events start" }
            ))
            .with_help("set cache-mode to read or none"),
        );
    }
}

fn jobs(workflow: &Workflow) -> impl Iterator<Item = &Job> {
    workflow.jobs.iter().flat_map(|jobs| &jobs.jobs)
}
