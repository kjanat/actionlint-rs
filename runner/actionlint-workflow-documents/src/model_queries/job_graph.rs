use std::collections::HashMap;
use std::collections::HashSet;
use std::ops::Range;

use actionlint_actions_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_diagnostics::source_text::Span;

use crate::model::Job;
use crate::model::Spanned;
use crate::model::Workflow;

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
    /// The positions in `rejected_needs` of the needs of the job with each id.
    rejected_needs_by_job_id: HashMap<Span, Range<usize>>,
}

impl<'project> JobGraph<'project> {
    pub fn rejected_needs_of(&self, job: &Job) -> Vec<RejectedNeed<'project>> {
        self.rejected_needs_by_job_id
            .get(&job.id.span)
            .and_then(|positions| self.rejected_needs.get(positions.clone()))
            .unwrap_or_default()
            .to_vec()
    }
}

struct Need<'project> {
    job_id: &'project Spanned<String>,
    /// The needed id without its case, as the runner compares job ids.
    key: String,
}

struct JobWithNeeds<'project> {
    job: &'project Job,
    key: String,
    needs: Vec<Need<'project>>,
}

impl<'project> JobWithNeeds<'project> {
    fn of(job: &'project Job) -> Self {
        Self {
            job,
            key: ordinal_ignore_case_key(&job.id.value),
            needs: job
                .needs
                .iter()
                .flat_map(|needs| &needs.job_ids)
                .map(|job_id| Need {
                    job_id,
                    key: ordinal_ignore_case_key(&job_id.value),
                })
                .collect(),
        }
    }
}

/// The ordering follows `ConvertToJobs` in the runner.
///
/// - [`WorkflowTemplateConverter.cs`, line 1246][convert-to-jobs]
///
/// [convert-to-jobs]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L1246
pub fn job_graph_of(workflow: &Workflow) -> JobGraph<'_> {
    let jobs: Vec<JobWithNeeds<'_>> = workflow
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .map(JobWithNeeds::of)
        .collect();
    let entry = if jobs.iter().any(|job| job.needs.is_empty()) {
        JobGraphEntry::HasJobWithoutNeeds
    } else {
        JobGraphEntry::NoJobWithoutNeeds
    };
    let startable = keys_of_startable_jobs(&jobs);
    let pending: Vec<PendingJob<'_, '_>> = jobs
        .iter()
        .map(|job| PendingJob {
            job,
            needs: job
                .needs
                .iter()
                .filter(|need| !startable.contains(need.key.as_str()))
                .collect(),
        })
        .filter(|pending| !pending.needs.is_empty())
        .collect();
    let places_in_cycles = groups_of_jobs_that_need_each_other(&pending, |_| {});
    let mut rejected_needs = Vec::new();
    let mut rejected_needs_by_job_id = HashMap::new();
    for pending_job in &pending {
        let first = rejected_needs.len();
        rejected_needs.extend(pending_job.needs.iter().filter_map(|need| {
            let reason = match places_in_cycles.get(need.key.as_str()) {
                None => RejectedNeedReason::UnknownJob,
                Some(PlaceInCycles::OnACycle) => RejectedNeedReason::DependencyCycle,
                Some(PlaceInCycles::BehindACycleOrAnUnknownJob) => return None,
            };
            Some(RejectedNeed {
                job: pending_job.job.job,
                need: need.job_id,
                reason,
            })
        }));
        rejected_needs_by_job_id.insert(pending_job.job.job.id.span, first..rejected_needs.len());
    }
    JobGraph {
        entry,
        rejected_needs,
        rejected_needs_by_job_id,
    }
}

/// The ids of the jobs that start once every job they need has run.
fn keys_of_startable_jobs<'jobs>(jobs: &'jobs [JobWithNeeds<'_>]) -> HashSet<&'jobs str> {
    let mut jobs_that_need: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut unmet_need_counts: Vec<usize> = Vec::new();
    for (position, job) in jobs.iter().enumerate() {
        let distinct_needs: HashSet<&str> =
            job.needs.iter().map(|need| need.key.as_str()).collect();
        unmet_need_counts.push(distinct_needs.len());
        for need in distinct_needs {
            jobs_that_need.entry(need).or_default().push(position);
        }
    }
    let mut startable = HashSet::new();
    let mut ready: Vec<usize> = (0..jobs.len())
        .filter(|position| unmet_need_counts[*position] == 0)
        .collect();
    while let Some(position) = ready.pop() {
        let key = jobs[position].key.as_str();
        if !startable.insert(key) {
            continue;
        }
        for waiting in jobs_that_need.remove(key).unwrap_or_default() {
            unmet_need_counts[waiting] -= 1;
            if unmet_need_counts[waiting] == 0 {
                ready.push(waiting);
            }
        }
    }
    startable
}

/// A job that never starts, with the needs that keep it from starting.
struct PendingJob<'jobs, 'project> {
    job: &'jobs JobWithNeeds<'project>,
    needs: Vec<&'jobs Need<'project>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaceInCycles {
    OnACycle,
    BehindACycleOrAnUnknownJob,
}

struct Visit {
    job: usize,
    next_need: usize,
}

/// Finds for each pending job id whether that job needs itself through others.
///
/// `follows` receives each need the search follows.
///
/// This is Tarjan's search for strongly connected components, with a list in place of recursion.
fn groups_of_jobs_that_need_each_other<'jobs>(
    pending: &'jobs [PendingJob<'jobs, '_>],
    mut follows: impl FnMut(&Need<'_>),
) -> HashMap<&'jobs str, PlaceInCycles> {
    let mut job_with_key: HashMap<&str, usize> = HashMap::new();
    for (position, pending_job) in pending.iter().enumerate() {
        job_with_key.entry(&pending_job.job.key).or_insert(position);
    }
    let mut places = HashMap::new();
    let mut discovered: Vec<Option<usize>> = vec![None; pending.len()];
    let mut lowest_reached: Vec<usize> = vec![0; pending.len()];
    let mut is_open: Vec<bool> = vec![false; pending.len()];
    let mut open: Vec<usize> = Vec::new();
    let mut discovered_count = 0;
    for start in 0..pending.len() {
        if discovered[start].is_some() {
            continue;
        }
        let mut visits = vec![Visit {
            job: start,
            next_need: 0,
        }];
        while let Some(visit) = visits.last_mut() {
            let job = visit.job;
            if visit.next_need == 0 && discovered[job].is_none() {
                discovered[job] = Some(discovered_count);
                lowest_reached[job] = discovered_count;
                discovered_count += 1;
                open.push(job);
                is_open[job] = true;
            }
            if let Some(need) = pending[job].needs.get(visit.next_need) {
                visit.next_need += 1;
                follows(need);
                let Some(needed) = job_with_key.get(need.key.as_str()).copied() else {
                    continue;
                };
                match discovered[needed] {
                    None => visits.push(Visit {
                        job: needed,
                        next_need: 0,
                    }),
                    Some(order) if is_open[needed] => {
                        lowest_reached[job] = lowest_reached[job].min(order);
                    }
                    Some(_) => {}
                }
                continue;
            }
            visits.pop();
            if let Some(needing) = visits.last() {
                lowest_reached[needing.job] = lowest_reached[needing.job].min(lowest_reached[job]);
            }
            if discovered[job] != Some(lowest_reached[job]) {
                continue;
            }
            let first_of_group = open.iter().rposition(|member| *member == job).unwrap_or(0);
            let group = open.split_off(first_of_group);
            let needs_itself = pending[job]
                .needs
                .iter()
                .any(|need| need.key == pending[job].job.key);
            let place = if group.len() > 1 || needs_itself {
                PlaceInCycles::OnACycle
            } else {
                PlaceInCycles::BehindACycleOrAnUnknownJob
            };
            for member in group {
                is_open[member] = false;
                places
                    .entry(pending[member].job.key.as_str())
                    .or_insert(place);
            }
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_reading::read_document;
    use crate::model::Document;
    use crate::model::DocumentKind;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::SourceText;

    #[test]
    fn a_search_for_cycles_follows_each_need_once() {
        let followed = [10, 1000].map(|job_count: usize| {
            let jobs: String = (0..job_count)
                .map(|number| {
                    let next = (number + 1) % job_count;
                    format!("  job{number}: {{needs: [job{next}, job0]}}\n")
                })
                .collect();
            let text = include_str!("fixtures/jobs-with-two-needs-to-fill-workflow.yml")
                .replace("  JOBS\n", &jobs);
            let source = SourceText::new(SourceId::new(0), "ci.yml", text).unwrap();
            let Some(Document::WorkflowFile(workflow)) =
                read_document(&source, DocumentKind::Workflow).model
            else {
                panic!("no workflow");
            };
            let jobs: Vec<JobWithNeeds<'_>> = workflow
                .jobs
                .iter()
                .flat_map(|jobs| &jobs.jobs)
                .map(JobWithNeeds::of)
                .collect();
            let pending: Vec<PendingJob<'_, '_>> = jobs
                .iter()
                .map(|job| PendingJob {
                    job,
                    needs: job.needs.iter().collect(),
                })
                .collect();
            let mut followed_need_count = 0;
            groups_of_jobs_that_need_each_other(&pending, |_| followed_need_count += 1);
            followed_need_count
        });
        similar_asserts::assert_eq!(actual: followed, expected: [20, 2000]);
    }
}
