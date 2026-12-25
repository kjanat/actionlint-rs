use std::collections::VecDeque;

use actionlint_github_actions_expressions::runner_values::equals_ordinal_ignore_case;

use crate::model::{Job, Spanned, Workflow};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RejectedNeedReason {
    DependencyCycle,
    UnknownJob,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RejectedNeed<'project> {
    pub job: &'project Job,
    pub need: &'project Spanned<String>,
    pub reason: RejectedNeedReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobGraphEntry {
    HasJobWithoutNeeds,
    NoJobWithoutNeeds,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JobGraph<'project> {
    pub entry: JobGraphEntry,
    pub rejected_needs: Vec<RejectedNeed<'project>>,
}

impl<'project> JobGraph<'project> {
    pub fn rejected_needs_of(&self, job: &Job) -> Vec<RejectedNeed<'project>> {
        self.rejected_needs
            .iter()
            .filter(|rejected| std::ptr::eq(rejected.job, job))
            .copied()
            .collect()
    }
}

struct PendingJob<'project> {
    job: &'project Job,
    needs: Vec<&'project Spanned<String>>,
}

/// The ordering follows `ConvertToJobs` in the runner.
///
/// - [`WorkflowTemplateConverter.cs`, line 1246][convert-to-jobs]
///
/// [convert-to-jobs]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L1246
pub fn job_graph_of(workflow: &Workflow) -> JobGraph<'_> {
    let jobs: Vec<&Job> = workflow.jobs.iter().flat_map(|jobs| &jobs.jobs).collect();
    let mut ready: VecDeque<&Job> = VecDeque::new();
    let mut pending: Vec<PendingJob<'_>> = Vec::new();
    for job in &jobs {
        let needs: Vec<&Spanned<String>> =
            job.needs.iter().flat_map(|needs| &needs.job_ids).collect();
        if needs.is_empty() {
            ready.push_back(job);
        } else {
            pending.push(PendingJob { job, needs });
        }
    }
    let entry = if ready.is_empty() {
        JobGraphEntry::NoJobWithoutNeeds
    } else {
        JobGraphEntry::HasJobWithoutNeeds
    };
    while let Some(current) = ready.pop_front() {
        let mut index = 0;
        while index < pending.len() {
            pending[index]
                .needs
                .retain(|need| !equals_ordinal_ignore_case(&need.value, &current.id.value));
            if pending[index].needs.is_empty() {
                ready.push_back(pending.remove(index).job);
            } else {
                index += 1;
            }
        }
    }
    let rejected_needs = pending
        .iter()
        .flat_map(|pending_job| {
            pending_job.needs.iter().filter_map(|need| {
                Some(RejectedNeed {
                    job: pending_job.job,
                    need,
                    reason: rejected_need_reason(&pending, &need.value)?,
                })
            })
        })
        .collect();
    JobGraph {
        entry,
        rejected_needs,
    }
}

fn pending_job_named<'graph, 'project>(
    pending: &'graph [PendingJob<'project>],
    id: &str,
) -> Option<&'graph PendingJob<'project>> {
    pending
        .iter()
        .find(|pending_job| equals_ordinal_ignore_case(&pending_job.job.id.value, id))
}

fn rejected_need_reason(pending: &[PendingJob<'_>], needed: &str) -> Option<RejectedNeedReason> {
    let Some(start) = pending_job_named(pending, needed) else {
        return Some(RejectedNeedReason::UnknownJob);
    };
    let mut visited: Vec<&str> = Vec::new();
    let mut frontier: Vec<&PendingJob<'_>> = vec![start];
    while let Some(current) = frontier.pop() {
        for need in &current.needs {
            if equals_ordinal_ignore_case(&need.value, needed) {
                return Some(RejectedNeedReason::DependencyCycle);
            }
            let seen = visited
                .iter()
                .any(|visited_id| equals_ordinal_ignore_case(visited_id, &need.value));
            if !seen {
                visited.push(&need.value);
                frontier.extend(pending_job_named(pending, &need.value));
            }
        }
    }
    None
}
