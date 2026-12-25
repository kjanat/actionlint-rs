use actionlint_diagnostic::{GithubRejection, Severity};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::{JobNeeds, JobNeedsView};
use actionlint_workflow_documents::model_queries::RejectedNeedReason;

use crate::source_text_edits::{close_spelling_rename, report_with_fix_when_available};

pub struct JobNeedsCheck;

pub const NEEDS_UNKNOWN_JOB: RuleCode = RuleCode::new("needs-unknown-job", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const NEEDS_DEPENDENCY_CYCLE: RuleCode =
    RuleCode::new("needs-dependency-cycle", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

impl Rule for JobNeedsCheck {
    type Subject = JobNeeds;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "job-needs",
        "Report needs on unknown jobs and on jobs that a dependency cycle keeps from starting",
        &[&NEEDS_UNKNOWN_JOB, &NEEDS_DEPENDENCY_CYCLE],
    );

    fn check<'project>(
        &self,
        subject: &JobNeedsView<'project>,
        context: &RuleContext<'project, JobNeeds>,
        report: &mut Reporter,
    ) {
        let job = &subject.job.id.value;
        let job_ids_not_needed_yet: Vec<&str> = context
            .scope()
            .document
            .workflow()
            .and_then(|workflow| workflow.jobs.as_ref())
            .map(|jobs| {
                jobs.jobs
                    .iter()
                    .map(|other| other.id.value.as_str())
                    .filter(|other| {
                        other != job
                            && !subject
                                .needs
                                .job_ids
                                .iter()
                                .any(|needed| needed.value == *other)
                    })
                    .collect()
            })
            .unwrap_or_default();
        for rejected in &subject.rejected {
            let need = &rejected.need.value;
            let (code, message) = match rejected.reason {
                RejectedNeedReason::UnknownJob => (
                    &NEEDS_UNKNOWN_JOB,
                    format!(
                        "job \"{job}\" needs job \"{need}\", and the workflow has no job with that id"
                    ),
                ),
                RejectedNeedReason::DependencyCycle => (
                    &NEEDS_DEPENDENCY_CYCLE,
                    format!(
                        "job \"{job}\" needs job \"{need}\", and \"{need}\" depends on itself through needs, so neither job starts"
                    ),
                ),
            };
            let rename = match rejected.reason {
                RejectedNeedReason::UnknownJob => close_spelling_rename(
                    context,
                    rejected.need.span,
                    need,
                    job_ids_not_needed_yet.iter().copied(),
                ),
                RejectedNeedReason::DependencyCycle => None,
            };
            report_with_fix_when_available(report, code, rejected.need.span, message, rename);
        }
    }
}
