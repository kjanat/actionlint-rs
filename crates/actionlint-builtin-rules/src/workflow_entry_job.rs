use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::WorkflowFile;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model_queries::JobGraphEntry;
use actionlint_workflow_documents::model_queries::job_graph_of;

pub struct WorkflowEntryJob;

pub const NO_JOB_WITHOUT_NEEDS: RuleCode = RuleCode::new("no-job-without-needs", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

impl Rule for WorkflowEntryJob {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "workflow-entry-job",
        "Require a job without needs, the job a workflow run starts with",
        &[&NO_JOB_WITHOUT_NEEDS],
    );

    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        _context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        let Some(jobs) = &subject.jobs else {
            return;
        };
        // `ConvertToJobs` in the runner rejects a workflow without a ready job.
        //
        // - [`WorkflowTemplateConverter.cs`, lines 1283 to 1287][no-ready-job]
        //
        // [no-ready-job]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L1283-L1287
        if job_graph_of(subject).entry == JobGraphEntry::NoJobWithoutNeeds {
            let message = if jobs.jobs.is_empty() {
                DiagnosticWording::stating("the workflow has no jobs")
            } else {
                DiagnosticWording::stating("every job has needs, so no job can start")
            };
            report.report(&NO_JOB_WITHOUT_NEEDS, jobs.span, message);
        }
    }
}
