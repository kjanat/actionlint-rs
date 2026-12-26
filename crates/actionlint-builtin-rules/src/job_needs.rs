use actionlint_diagnostic::DistinctValues;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_project_model::ProjectDocument;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::JobNeeds;
use actionlint_rule_analysis::subjects::JobNeedsView;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model_queries::RejectedNeedReason;

use crate::source_text_edits::rename_to_close_spelling;
use crate::source_text_edits::report_with_fix_when_available;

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
            let close = match rejected.reason {
                RejectedNeedReason::UnknownJob => context
                    .scope()
                    .document
                    .job_ids_by_spelling()
                    .single_close_spelling_among(need, is_not_needed_yet),
                RejectedNeedReason::DependencyCycle => None,
            };
            let (code, message) = match rejected.reason {
                RejectedNeedReason::UnknownJob => (
                    &NEEDS_UNKNOWN_JOB,
                    match close {
                        Some(close) => format!(
                            "Did you mean \"{}\"? The workflow has no job \"{need}\"",
                            close.candidate
                        ),
                        None => format!(
                            "Job \"{job}\" needs \"{need}\", but the workflow has no job with that ID"
                        ),
                    },
                ),
                RejectedNeedReason::DependencyCycle => (
                    &NEEDS_DEPENDENCY_CYCLE,
                    cycle_statement(context.scope().document, subject.job, need),
                ),
            };
            let rename = close.and_then(|close| {
                rename_to_close_spelling(context, rejected.need.span, need, close)
            });
            report_with_fix_when_available(report, code, rejected.need.span, message, rename);
        }
    }
}

fn cycle_statement(document: &ProjectDocument, job: &Job, need: &str) -> String {
    let id = &job.id.value;
    match document.job_named(need) {
        Some(needed) if needed.id == job.id => {
            format!("Job \"{id}\" needs itself, so it can't start")
        }
        Some(needed) if needs_directly(needed, id) => {
            format!("Jobs \"{id}\" and \"{need}\" need each other, so neither can start")
        }
        Some(needed) if document.is_or_needs_the_job(needed, job) => format!(
            "Job \"{id}\" needs \"{need}\", but \"{need}\" also waits for \"{id}\" through other jobs"
        ),
        Some(_) | None => format!(
            "Job \"{id}\" needs \"{need}\", but \"{need}\" is part of a needs cycle and can't start"
        ),
    }
}

fn needs_directly(job: &Job, id: &str) -> bool {
    job.needs.as_ref().is_some_and(|needs| {
        needs
            .job_ids
            .iter()
            .any(|needed| needed.value.eq_ignore_ascii_case(id))
    })
}
