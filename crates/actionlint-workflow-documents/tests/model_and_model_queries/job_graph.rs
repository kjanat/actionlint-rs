use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model_queries::JobGraphEntry;
use actionlint_workflow_documents::model_queries::RejectedNeedReason;
use actionlint_workflow_documents::model_queries::job_graph_of;

use crate::lowered_workflow;

fn rejected_needs(workflow: &Workflow) -> Vec<(&str, &str, RejectedNeedReason)> {
    let graph = job_graph_of(workflow);
    workflow
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .flat_map(|job| graph.rejected_needs_of(job))
        .map(|rejected| {
            (
                rejected.job.id.value.as_str(),
                rejected.need.value.as_str(),
                rejected.reason,
            )
        })
        .collect()
}

#[test]
fn a_need_is_rejected_when_no_job_has_the_id_or_the_needed_job_needs_itself() {
    let workflow = lowered_workflow(include_str!(
        "fixtures/needs-of-jobs-that-never-start-workflow.yml"
    ));
    similar_asserts::assert_eq!(
        actual: rejected_needs(&workflow),
        expected: [
            ("itself", "Itself", RejectedNeedReason::DependencyCycle),
            ("left", "right", RejectedNeedReason::DependencyCycle),
            ("right", "left", RejectedNeedReason::DependencyCycle),
            ("behind-the-cycle", "left", RejectedNeedReason::DependencyCycle),
            ("behind-an-unknown-job", "missing", RejectedNeedReason::UnknownJob),
        ]
    );
}

/// A search from every need through the whole cycle visits 25 million jobs.
#[test]
fn a_cycle_through_five_thousand_jobs_rejects_the_need_of_each_job() {
    const JOB_COUNT: usize = 5000;
    let jobs: String = (0..JOB_COUNT)
        .map(|number| {
            let next = (number + 1) % JOB_COUNT;
            format!("  job{number}: {{needs: job{next}}}\n")
        })
        .collect();
    let workflow = lowered_workflow(
        &include_str!("fixtures/cycle-of-needs-to-fill-workflow.yml").replace("  JOBS\n", &jobs),
    );
    let graph = job_graph_of(&workflow);
    similar_asserts::assert_eq!(actual: graph.entry, expected: JobGraphEntry::NoJobWithoutNeeds);
    let mut needs_without_a_cycle = graph.rejected_needs.clone();
    needs_without_a_cycle.retain(|rejected| rejected.reason != RejectedNeedReason::DependencyCycle);
    similar_asserts::assert_eq!(
        actual: (graph.rejected_needs.len(), needs_without_a_cycle),
        expected: (JOB_COUNT, vec![])
    );
}
