use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Job, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{Job as JobDeclaration, JobKind};

pub struct JobTimeout;

pub const JOB_WITHOUT_TIMEOUT: RuleCode = RuleCode {
    name: "job-without-timeout",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for JobTimeout {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "job-timeout",
        description: "Require timeout-minutes on every job that runs steps",
        codes: &[&JOB_WITHOUT_TIMEOUT],
    };

    /// A job without timeout-minutes runs for up to 360 minutes:
    /// <https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idtimeout-minutes>
    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        _context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let JobKind::StepRunning(job) = &subject.kind else {
            return;
        };
        if job.timeout_minutes.is_some() || job.steps.is_none() {
            return;
        }
        report.report(
            &JOB_WITHOUT_TIMEOUT,
            subject.id.span,
            DiagnosticWording::stating(format!(
                "job \"{}\" sets no timeout-minutes, so a hung step keeps the runner for 360 minutes",
                subject.id.value
            ))
            .with_help("set timeout-minutes on the job"),
        );
    }
}
