use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_semantic::DocumentId;
use actionlint_semantic::ProjectCallGraph;
use actionlint_semantic::ReadingsByKey;
use actionlint_semantic::ScriptEnvironment;
use actionlint_semantic::StepPosition;
use actionlint_semantic::StepSite;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::Step;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepSequenceItem;
use actionlint_workflow::model::StepSequenceItems;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model::TemplatedMappingEntry;
use actionlint_workflow::model::steps_in_sequence;
use actionlint_workflow::model_queries::RunnerPlatform;

/// What `preceding()` gives for an expression.
#[derive(Clone)]
pub enum StepsBeforeAnExpression<'project> {
    EarlierJobSteps(EarlierStepEnvironments<'project>),
    /// The expression stands outside the steps of a job.
    NoStepsOfAJob,
}

/// A variable in the `env` of a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepEnvironmentVariable<'project> {
    pub name: &'project str,
    /// The name and the value.
    pub span: Span,
    item: usize,
}

/// The variables and the action inputs that the steps before one step of a job name.
#[derive(Clone)]
pub struct EarlierStepEnvironments<'project> {
    job_steps: Rc<JobStepEnvironments<'project>>,
    earlier_items: usize,
    site: StepSite<'project>,
    graph: Rc<ProjectCallGraph<'project>>,
}

struct JobStepEnvironments<'project> {
    items: &'project [StepSequenceItem],
    read: OnceCell<NamesInJobSteps<'project>>,
}

/// The first item of `steps` with each name. A `parallel` group is one item.
#[derive(Default)]
struct NamesInJobSteps<'project> {
    variables: HashMap<&'project str, StepEnvironmentVariable<'project>>,
    variables_without_case: HashMap<String, StepEnvironmentVariable<'project>>,
    action_inputs_without_case: HashMap<String, usize>,
    first_item_with_unlisted_variables: Option<usize>,
}

impl<'project> EarlierStepEnvironments<'project> {
    fn environment(&self, local: bool) -> ScriptEnvironment {
        self.graph
            .step_environments()
            .environment_at(&self.graph, self.site, &[], local)
    }

    pub fn surrounding_env_may_declare(
        &self,
        local: bool,
        name: &str,
        platform: RunnerPlatform,
    ) -> bool {
        let env = self.environment(local);
        !env.unknown_names.is_empty()
            || env.variables.values().any(|variable| {
                variable.name == name
                    || (platform != RunnerPlatform::MacOsOrLinux
                        && ordinal_ignore_case_key(&variable.name) == ordinal_ignore_case_key(name))
            })
    }

    pub fn may_set_unlisted_variables(&self) -> bool {
        self.names()
            .first_item_with_unlisted_variables
            .is_some_and(|item| item < self.earlier_items)
            || !self.environment(false).unknown_names.is_empty()
    }

    pub fn passes_action_input(&self, name: &str) -> bool {
        self.names()
            .action_inputs_without_case
            .get(&ordinal_ignore_case_key(name))
            .is_some_and(|item| *item < self.earlier_items)
    }

    /// The first variable with exactly this name.
    pub fn variable(&self, name: &str) -> Option<StepEnvironmentVariable<'project>> {
        self.when_earlier(self.names().variables.get(name))
    }

    pub fn variable_case_insensitive(
        &self,
        name: &str,
    ) -> Option<StepEnvironmentVariable<'project>> {
        self.when_earlier(
            self.names()
                .variables_without_case
                .get(&ordinal_ignore_case_key(name)),
        )
    }

    fn when_earlier(
        &self,
        variable: Option<&StepEnvironmentVariable<'project>>,
    ) -> Option<StepEnvironmentVariable<'project>> {
        variable
            .copied()
            .filter(|variable| variable.item < self.earlier_items)
    }

    fn names(&self) -> &NamesInJobSteps<'project> {
        self.job_steps
            .read
            .get_or_init(|| names_in_job_steps(self.job_steps.items))
    }
}

/// The step environments of each job that the occurrences of a subject have reached.
#[derive(Default)]
pub(crate) struct StepEnvironmentsOfJobs<'project> {
    by_job_id: ReadingsByKey<(DocumentId, Span), JobStepEnvironments<'project>>,
}

impl<'project> StepEnvironmentsOfJobs<'project> {
    pub(crate) fn before(
        &self,
        site: &StepSite<'project>,
        graph: Rc<ProjectCallGraph<'project>>,
    ) -> StepsBeforeAnExpression<'project> {
        let StepSequenceOwner::Job { job, .. } = site.owner else {
            return StepsBeforeAnExpression::NoStepsOfAJob;
        };
        let (StepPosition::Sequential { earlier }
        | StepPosition::InsideParallelGroup {
            earlier_than_group: earlier,
        }) = site.position;
        let earlier_items = match earlier {
            StepSequenceItems::WithParallelGroups(items) => items.len(),
            StepSequenceItems::StepsOnly(steps) => steps.len(),
        };
        let job_steps = self
            .by_job_id
            .get_or_read((site.document.id(), job.id.span), || JobStepEnvironments {
                items: items_of_job(job),
                read: OnceCell::new(),
            });
        StepsBeforeAnExpression::EarlierJobSteps(EarlierStepEnvironments {
            job_steps,
            earlier_items,
            site: *site,
            graph,
        })
    }
}

fn items_of_job(job: &Job) -> &[StepSequenceItem] {
    match &job.kind {
        JobKind::StepRunning(step_running) => step_running
            .steps
            .as_ref()
            .map_or(&[], |steps| steps.items.as_slice()),
        JobKind::ReusableWorkflowCall(_) => &[],
    }
}

fn names_in_job_steps<'project>(items: &'project [StepSequenceItem]) -> NamesInJobSteps<'project> {
    let mut names = NamesInJobSteps::default();
    for (item, step_or_group) in items.iter().enumerate() {
        let steps = std::slice::from_ref(step_or_group);
        for step in steps_in_sequence(StepSequenceItems::WithParallelGroups(steps)) {
            names.add_step(item, step);
        }
    }
    names
}

impl<'project> NamesInJobSteps<'project> {
    fn add_step(&mut self, item: usize, step: &'project Step) {
        if let StepExecution::UsesAction(uses) = &step.execution {
            match &uses.inputs {
                Some(Templated::Literal(inputs)) => {
                    for entry in &inputs.value.entries {
                        match entry {
                            TemplatedMappingEntry::Named { name, .. } => {
                                self.action_inputs_without_case
                                    .entry(ordinal_ignore_case_key(&name.value))
                                    .or_insert(item);
                            }
                            TemplatedMappingEntry::ComputedName { .. }
                            | TemplatedMappingEntry::Inserted { .. } => {
                                self.first_item_with_unlisted_variables.get_or_insert(item);
                            }
                        }
                    }
                }
                Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                    self.first_item_with_unlisted_variables.get_or_insert(item);
                }
                None => {}
            }
        }
        if let Some(Templated::Literal(environment)) = step.environment_variables() {
            for entry in &environment.value.entries {
                let TemplatedMappingEntry::Named { name, value } = entry else {
                    continue;
                };
                let variable = StepEnvironmentVariable {
                    name: &name.value,
                    span: name.span.cover(value.span()),
                    item,
                };
                self.variables.entry(&name.value).or_insert(variable);
                self.variables_without_case
                    .entry(ordinal_ignore_case_key(&name.value))
                    .or_insert(variable);
            }
        }
    }
}
