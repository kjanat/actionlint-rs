use crate::pinned_sources;
use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, JobNeeds, JobNeedsView, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_semantic_facts::UnsatisfiedNeedReason;

pub struct JobNeedsCheck;

pub const NEEDS_UNKNOWN_JOB: RuleCode = RuleCode {
    name: "needs-unknown-job",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs",
            1326,
        ),
    ),
};

pub const NEEDS_DEPENDENCY_CYCLE: RuleCode = RuleCode {
    name: "needs-dependency-cycle",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs",
            1322,
        ),
    ),
};

pub const NEEDS_JOB_THAT_NEVER_STARTS: RuleCode = RuleCode {
    name: "needs-job-that-never-starts",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs",
            1322,
        ),
    ),
};

impl Rule for JobNeedsCheck {
    type Subject = JobNeeds;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "job-needs",
        description: "Report needs on unknown jobs and on jobs that a dependency cycle keeps from starting",
        codes: &[
            &NEEDS_UNKNOWN_JOB,
            &NEEDS_DEPENDENCY_CYCLE,
            &NEEDS_JOB_THAT_NEVER_STARTS,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &JobNeedsView<'project>,
        _context: &RuleContext<'project, JobNeeds>,
        report: &mut Reporter,
    ) {
        let job = &subject.job.id.value;
        for unsatisfied in &subject.unsatisfied {
            let need = &unsatisfied.need.value;
            let (code, message) = match unsatisfied.reason {
                UnsatisfiedNeedReason::UnknownJob => (
                    &NEEDS_UNKNOWN_JOB,
                    format!(
                        "job \"{job}\" needs job \"{need}\", and the workflow has no job with that id"
                    ),
                ),
                UnsatisfiedNeedReason::DependencyCycle => (
                    &NEEDS_DEPENDENCY_CYCLE,
                    format!(
                        "job \"{job}\" needs job \"{need}\", and \"{need}\" depends on itself through needs, so neither job starts"
                    ),
                ),
                UnsatisfiedNeedReason::NeededJobNeverStarts => (
                    &NEEDS_JOB_THAT_NEVER_STARTS,
                    format!(
                        "job \"{job}\" needs job \"{need}\", and \"{need}\" never starts because it waits on a dependency cycle or an unknown job"
                    ),
                ),
            };
            report.report(code, unsatisfied.need.span, message);
        }
    }
}
