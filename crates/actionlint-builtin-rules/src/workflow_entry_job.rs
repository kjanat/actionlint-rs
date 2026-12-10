use crate::pinned_sources;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowFile,
};
use actionlint_semantic_facts::{JobGraphEntry, job_graph_of};
use actionlint_workflow_model::Workflow;

pub struct WorkflowEntryJob;

pub const NO_JOB_WITHOUT_NEEDS: RuleCode = RuleCode {
    name: "no-job-without-needs",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs",
            1285,
        ),
    ),
};

impl Rule for WorkflowEntryJob {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "workflow-entry-job",
        description: "Require a job without needs, the job a workflow run starts with",
        codes: &[&NO_JOB_WITHOUT_NEEDS],
        code_families: &[],
    };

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
                DiagnosticWording::stating("jobs has no job")
                    .with_help("a workflow needs at least one job without needs to start")
            } else {
                DiagnosticWording::stating("every job has needs, so no job can start")
                    .with_help("give at least one job no needs")
            };
            report.report(&NO_JOB_WITHOUT_NEEDS, jobs.span, message);
        }
    }
}
