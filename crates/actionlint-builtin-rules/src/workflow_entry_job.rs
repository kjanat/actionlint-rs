use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowFile,
};
use actionlint_semantic_facts::{JobGraphEntry, job_graph_of};
use actionlint_workflow_model::Workflow;

pub struct WorkflowEntryJob;

pub const NO_JOB_WITHOUT_NEEDS: RuleCode = RuleCode {
    name: "no-job-without-needs",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

impl Rule for WorkflowEntryJob {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "workflow-entry-job",
        description: "Require a job without needs, the job a workflow run starts with",
        codes: &[&NO_JOB_WITHOUT_NEEDS],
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
        // ConvertToJobs rejects a workflow without a ready job at upstream/actions-runner src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs:1281.
        if job_graph_of(subject).entry == JobGraphEntry::NoJobWithoutNeeds {
            let message = if jobs.jobs.is_empty() {
                "jobs has no job; a workflow needs at least one job without needs to start"
            } else {
                "every job has needs, so no job can start; give at least one job no needs"
            };
            report.report(&NO_JOB_WITHOUT_NEEDS, jobs.span, message);
        }
    }
}
