use crate::github_probe_runs;
use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, Job, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_workflow_model::{Job as JobDeclaration, JobKind};

pub struct EmptyJob;

pub const JOB_WITHOUT_STEPS: RuleCode = RuleCode {
    name: "job-without-steps",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::JOB_WITH_EMPTY_STEPS_PROBE,
                github_probe_runs::JOB_WITHOUT_STEPS_KEY_PROBE,
            ],
        },
    ),
};

impl Rule for EmptyJob {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "empty-job",
        description: "Report jobs that neither run steps nor call a reusable workflow",
        codes: &[&JOB_WITHOUT_STEPS],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        _context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let JobKind::StepRunning(step_running) = &subject.kind else {
            return;
        };
        let has_steps = step_running
            .steps
            .as_ref()
            .is_some_and(|steps| !steps.items.is_empty());
        if !has_steps {
            report.report(
                &JOB_WITHOUT_STEPS,
                subject.id.span,
                format!(
                    "job \"{}\" has no steps and calls no reusable workflow, and GitHub Actions rejects such a job",
                    subject.id.value
                ),
            );
        }
    }
}
