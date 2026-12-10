use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    BlockSite, BlockView, CacheModeDeclaration, GithubRunEffect, Reporter, Rule, RuleCode,
    RuleContext, RuleMetadata, ScopeOwner,
};
use actionlint_workflow_model::{CacheMode, Job, Spanned, Workflow};

use crate::trigger_trust::low_trust_event_names;

pub struct CacheWriteUntrusted;

pub const CACHE_WRITES_ON_LOW_TRUST_TRIGGER: RuleCode = RuleCode {
    name: "cache-writes-on-low-trust-trigger",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for CacheWriteUntrusted {
    type Subject = CacheModeDeclaration;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "cache-write-untrusted",
        description: "Report a cache-mode that grants cache writes in a workflow that low-trust events start",
        codes: &[&CACHE_WRITES_ON_LOW_TRUST_TRIGGER],
        code_families: &[],
    };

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
            BlockSite::Job { job } => job.condition.is_none(),
            BlockSite::Workflow => {
                jobs(workflow).any(|job| job.condition.is_none() && job.cache_mode.is_none())
            }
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
