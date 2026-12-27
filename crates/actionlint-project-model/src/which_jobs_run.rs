use std::collections::HashMap;

use actionlint_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::Condition;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model_queries::StaticCondition;
use actionlint_workflow_documents::model_queries::calls_a_status_function_that_can_be_true_after_a_skipped_need;
use actionlint_workflow_documents::model_queries::static_condition_with_known_references;

use crate::documents::DocumentId;
use crate::documents::ProjectDocument;
use crate::project::Project;
use crate::uses_sites::UsesResolution;
use crate::uses_sites::UsesSiteId;
use crate::values_given_by_caller::ValuesGivenByCaller;

#[derive(Clone, Copy)]
pub(crate) struct JobInItsWorkflow<'project> {
    pub(crate) document: &'project ProjectDocument,
    pub(crate) job: &'project Job,
}

impl<'project> JobInItsWorkflow<'project> {
    /// Each needed job, and `None` for a name that no job of the workflow has.
    fn needed_jobs(self) -> impl Iterator<Item = Option<Self>> {
        let needs = self.job.needs.iter().flat_map(|needs| &needs.job_ids);
        needs.map(move |name| {
            let job = self.document.jobs_with_id(&name.value).next()?;
            Some(Self { job, ..self })
        })
    }

    /// The jobs of the workflow that the job calls, and `None` when that workflow is unknown.
    fn jobs_of_the_called_workflow(self, project: &'project Project) -> Option<Vec<Self>> {
        let JobKind::ReusableWorkflowCall(call) = &self.job.kind else {
            return Some(Vec::new());
        };
        let site = UsesSiteId::job(self.document.id(), call.uses.as_ref()?);
        let UsesResolution::ReusableWorkflow(document) = project.uses_resolution(site)? else {
            return None;
        };
        jobs_in_their_workflow(project.document(document)?).map(Iterator::collect)
    }
}

pub(crate) fn jobs_in_their_workflow(
    document: &ProjectDocument,
) -> Option<impl Iterator<Item = JobInItsWorkflow<'_>>> {
    let jobs = document.workflow()?.jobs.iter().flat_map(|jobs| &jobs.jobs);
    Some(jobs.map(move |job| JobInItsWorkflow { document, job }))
}

pub(crate) fn condition_truth(
    condition: Option<&Condition>,
    values: &ValuesGivenByCaller,
) -> ConditionTruth {
    match static_condition_with_known_references(condition, &|path| values.known_value(path)) {
        StaticCondition::Absent | StaticCondition::ConstantTrue => ConditionTruth::AlwaysTrue,
        StaticCondition::ConstantFalse => ConditionTruth::AlwaysFalse,
        StaticCondition::DependsOnRuntime => ConditionTruth::DecidedAtRuntime,
    }
}

fn ignores_a_skipped_need(job: &Job) -> bool {
    job.condition
        .as_ref()
        .is_some_and(calls_a_status_function_that_can_be_true_after_a_skipped_need)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum EffectOfASkippedNeed {
    SkipsTheJob,
    CanSkipTheJob,
}

/// A job on a chain of needs, with what its skip does to the jobs at the start of that chain.
#[derive(Default)]
struct NeededJob {
    is_skipped_and_skips_the_job: bool,
    leaves_it_to_the_run: bool,
    /// The positions of the needed jobs that lead to this one.
    led_to_by: Vec<usize>,
}

#[derive(Default)]
struct ChainsOfNeeds<'project> {
    positions: HashMap<(DocumentId, Span, EffectOfASkippedNeed), usize>,
    needed_jobs: Vec<NeededJob>,
    unread: Vec<(usize, JobInItsWorkflow<'project>, EffectOfASkippedNeed)>,
}

impl<'project> ChainsOfNeeds<'project> {
    fn position_of(
        &mut self,
        job: JobInItsWorkflow<'project>,
        effect: EffectOfASkippedNeed,
    ) -> usize {
        *self
            .positions
            .entry((job.document.id(), job.job.span, effect))
            .or_insert_with(|| {
                let position = self.needed_jobs.len();
                self.needed_jobs.push(NeededJob::default());
                self.unread.push((position, job, effect));
                position
            })
    }

    fn read_every_needed_job(
        &mut self,
        project: &'project Project,
        document: DocumentId,
        values: &ValuesGivenByCaller,
    ) {
        let of_another_file = ValuesGivenByCaller::default();
        while let Some((position, needed, effect)) = self.unread.pop() {
            let values_there = if needed.document.id() == document {
                values
            } else {
                &of_another_file
            };
            let mut read = NeededJob::default();
            match (
                condition_truth(needed.job.condition.as_ref(), values_there),
                effect,
            ) {
                (ConditionTruth::AlwaysTrue, _) => {}
                (ConditionTruth::AlwaysFalse, EffectOfASkippedNeed::SkipsTheJob) => {
                    read.is_skipped_and_skips_the_job = true;
                }
                (ConditionTruth::AlwaysFalse, EffectOfASkippedNeed::CanSkipTheJob)
                | (ConditionTruth::DecidedAtRuntime, _) => read.leaves_it_to_the_run = true,
            }
            let effect_of_its_needs = if ignores_a_skipped_need(needed.job) {
                EffectOfASkippedNeed::CanSkipTheJob
            } else {
                effect
            };
            let mut further: Vec<usize> = Vec::new();
            for need in needed.needed_jobs() {
                match need {
                    Some(need) => further.push(self.position_of(need, effect_of_its_needs)),
                    None => read.leaves_it_to_the_run = true,
                }
            }
            match needed.jobs_of_the_called_workflow(project) {
                Some(jobs) => further.extend(
                    jobs.into_iter()
                        .map(|job| self.position_of(job, EffectOfASkippedNeed::CanSkipTheJob)),
                ),
                None => read.leaves_it_to_the_run = true,
            }
            for next in further {
                self.needed_jobs[next].led_to_by.push(position);
            }
            let known = &mut self.needed_jobs[position];
            known.is_skipped_and_skips_the_job = read.is_skipped_and_skips_the_job;
            known.leaves_it_to_the_run = read.leaves_it_to_the_run;
        }
    }

    /// Whether each needed job is one for which `is_so` holds, or leads to one.
    fn leads_to_one(&self, is_so: impl Fn(&NeededJob) -> bool) -> Vec<bool> {
        let mut leads: Vec<bool> = self.needed_jobs.iter().map(&is_so).collect();
        let mut unread: Vec<usize> = (0..leads.len()).filter(|job| leads[*job]).collect();
        while let Some(job) = unread.pop() {
            for earlier in &self.needed_jobs[job].led_to_by {
                if !std::mem::replace(&mut leads[*earlier], true) {
                    unread.push(*earlier);
                }
            }
        }
        leads
    }
}

/// The chains of needs of a workflow, with the positions of the needs of each of its jobs. A need
/// that no job has the name of has no position.
fn chains_of_needs<'project>(
    project: &'project Project,
    document: &'project ProjectDocument,
    values: &ValuesGivenByCaller,
) -> (ChainsOfNeeds<'project>, Vec<Vec<Option<usize>>>) {
    let mut chains = ChainsOfNeeds::default();
    let needs_of_each_job = jobs_in_their_workflow(document)
        .into_iter()
        .flatten()
        .map(|job| {
            job.needed_jobs()
                .map(|need| {
                    need.map(|need| chains.position_of(need, EffectOfASkippedNeed::SkipsTheJob))
                })
                .collect()
        })
        .collect();
    chains.read_every_needed_job(project, document.id(), values);
    (chains, needs_of_each_job)
}

/// Whether GitHub runs each job of a workflow that runs, by the place of the id of the job.
///
/// GitHub skips a job after a skipped need, with `success()` as its `if` and without one:
/// [run 51732406241][skipped-need]. `always()`, `failure()` and `cancelled()` replace that check.
///
/// A skip reaches [every job in the chain of needs][needs]. No run shows what it does past a job
/// with `always()` that ran after it, or when a workflow that a needed job calls skips a job of its
/// own.
///
/// [skipped-need]: https://github.com/kjanat/action-ref-lab/actions/runs/51732406241
/// [needs]: https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idneeds
pub(crate) fn truth_that_each_job_runs(
    project: &Project,
    document: &ProjectDocument,
    values: &ValuesGivenByCaller,
) -> HashMap<Span, ConditionTruth> {
    let jobs = || jobs_in_their_workflow(document).into_iter().flatten();
    let (chains, needs_of_each_job) = chains_of_needs(project, document, values);
    let behind_a_skipped_job = chains.leads_to_one(|job| job.is_skipped_and_skips_the_job);
    let left_to_the_run = chains.leads_to_one(|job| job.leaves_it_to_the_run);
    jobs()
        .zip(needs_of_each_job)
        .map(|(job, needs)| {
            let own_truth = condition_truth(job.job.condition.as_ref(), values);
            let truth =
                if own_truth == ConditionTruth::AlwaysFalse || ignores_a_skipped_need(job.job) {
                    own_truth
                } else if needs
                    .iter()
                    .any(|need| need.is_some_and(|need| behind_a_skipped_job[need]))
                {
                    ConditionTruth::AlwaysFalse
                } else if needs
                    .iter()
                    .any(|need| need.is_none_or(|need| left_to_the_run[need]))
                {
                    ConditionTruth::DecidedAtRuntime
                } else {
                    own_truth
                };
            (job.job.id.span, truth)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocumentRole;
    use crate::ProjectBuilder;
    use actionlint_workflow_documents::model::DocumentKind;

    #[test]
    fn each_needed_job_is_read_once_for_all_the_jobs_behind_it() {
        let read = [10, 1000].map(|job_count: usize| {
            let jobs: String = (0..job_count)
                .map(|number| match number.checked_sub(1) {
                    Some(earlier) => format!("  job{number}: {{needs: job{earlier}}}\n"),
                    None => format!("  job{number}: {{}}\n"),
                })
                .collect();
            let mut builder = ProjectBuilder::new();
            let workflow = builder
                .add_document(
                    "ci.yml",
                    include_str!("fixtures/chain-of-needs-to-fill-workflow.yml")
                        .replace("  JOBS\n", &jobs),
                    DocumentKind::Workflow,
                    DocumentRole::WorkflowInWorkflowsDirectory,
                )
                .unwrap();
            let project = builder.build();
            let document = project.document(workflow).unwrap();
            let (chains, _) = chains_of_needs(&project, document, &ValuesGivenByCaller::default());
            let ways: usize = chains
                .needed_jobs
                .iter()
                .map(|job| job.led_to_by.len())
                .sum();
            (chains.needed_jobs.len(), ways)
        });
        similar_asserts::assert_eq!(actual: read, expected: [(9, 8), (999, 998)]);
    }
}
