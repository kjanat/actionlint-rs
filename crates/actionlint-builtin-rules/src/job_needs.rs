use actionlint_diagnostic::{DistinctValues, GithubRejection, Severity};
use actionlint_project_model::ProjectDocument;
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::{JobNeeds, JobNeedsView};
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model_queries::RejectedNeedReason;

use crate::source_text_edits::{rename_to_close_spelling, report_with_fix_when_available};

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
        let needed_job_ids: DistinctValues<&str> = subject
            .needs
            .job_ids
            .iter()
            .map(|needed| needed.value.as_str())
            .collect();
        let is_not_needed_yet = |other: &str| other != job && !needed_job_ids.contains(&other);
        for rejected in &subject.rejected {
            let need = &rejected.need.value;
            let (code, message) = match rejected.reason {
                RejectedNeedReason::UnknownJob => (
                    &NEEDS_UNKNOWN_JOB,
                    format!("job \"{job}\" needs job \"{need}\", which doesn't exist"),
                ),
                RejectedNeedReason::DependencyCycle => (
                    &NEEDS_DEPENDENCY_CYCLE,
                    cycle_statement(context.scope().document, subject.job, need),
                ),
            };
            let rename = match rejected.reason {
                RejectedNeedReason::UnknownJob => context
                    .scope()
                    .document
                    .job_ids_by_spelling()
                    .single_close_spelling_among(need, is_not_needed_yet)
                    .and_then(|close| {
                        rename_to_close_spelling(context, rejected.need.span, need, close)
                    }),
                RejectedNeedReason::DependencyCycle => None,
            };
            report_with_fix_when_available(report, code, rejected.need.span, message, rename);
        }
    }
}

fn cycle_statement(document: &ProjectDocument, job: &Job, need: &str) -> String {
    let id = &job.id.value;
    match document.job_named(need) {
        Some(needed) if needed.id == job.id => format!("job \"{id}\" needs itself"),
        Some(needed) if document.is_or_needs_the_job(needed, job) => {
            format!("job \"{id}\" and job \"{need}\" wait for each other")
        }
        Some(_) | None => format!("job \"{id}\" needs job \"{need}\", which waits for itself"),
    }
}
