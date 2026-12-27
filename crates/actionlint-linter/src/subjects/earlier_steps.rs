use std::cell::OnceCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::rc::Rc;

use actionlint_actions_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::DocumentId;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::ReadingsByKey;
use actionlint_project_model::StepPosition;
use actionlint_project_model::StepSite;
use actionlint_workflow_documents::model::EnvironmentVariables;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceItem;
use actionlint_workflow_documents::model::StepSequenceItems;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::steps_in_sequence;
use actionlint_workflow_documents::model_queries::RunnerPlatform;

/// What `preceding()` gives for an expression.
#[derive(Clone)]
pub enum StepsBeforeAnExpression<'project> {
    EarlierStepsOfTheJob(EarlierStepEnvironments<'project>),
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
}

struct JobStepEnvironments<'project> {
    document: &'project ProjectDocument,
    items: &'project [StepSequenceItem],
    workflow_variables: Rc<DeclaredVariables<'project>>,
    job_variables: DeclaredVariables<'project>,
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

/// The variables that one `env` declares, with the `defaults` beside it.
struct DeclaredVariables<'project> {
    document: &'project ProjectDocument,
    environment: Option<&'project Templated<EnvironmentVariables>>,
    defaults: Option<Span>,
    /// The names, when the file lists all of them and neither text may export more.
    names: OnceCell<Option<VariableNames<'project>>>,
}

#[derive(Default)]
struct VariableNames<'project> {
    as_written: HashSet<&'project str>,
    without_case: HashSet<String>,
}

impl<'project> DeclaredVariables<'project> {
    fn may_include(&self, name: &str, platform: RunnerPlatform) -> bool {
        self.names
            .get_or_init(|| self.read_names())
            .as_ref()
            .is_none_or(|names| {
                names.as_written.contains(name)
                    || (platform == RunnerPlatform::Windows
                        && names.without_case.contains(&ordinal_ignore_case_key(name)))
            })
    }

    fn read_names(&self) -> Option<VariableNames<'project>> {
        let environment_span = self.environment.map(Templated::span);
        if environment_span
            .into_iter()
            .chain(self.defaults)
            .any(|span| text_may_export_variables(self.document, span))
        {
            return None;
        }
        let mut names = VariableNames::default();
        let Some(environment) = self.environment else {
            return Some(names);
        };
        for entry in &environment.literal()?.entries {
            let TemplatedMappingEntry::Named { name, .. } = entry else {
                return None;
            };
            names.as_written.insert(&name.value);
            names
                .without_case
                .insert(ordinal_ignore_case_key(&name.value));
        }
        Some(names)
    }
}

impl<'project> EarlierStepEnvironments<'project> {
    /// Whether the `env` of the workflow, of the job or of the step itself may declare a variable.
    ///
    /// It may when it declares the name, when the file leaves some of the names open, and when the
    /// `env` or the `defaults` may export more.
    pub fn may_be_declared_around_the_step(
        &self,
        step: &'project Step,
        name: &str,
        platform: RunnerPlatform,
    ) -> bool {
        let step_variables = DeclaredVariables {
            document: self.job_steps.document,
            environment: step.environment_variables(),
            defaults: None,
            names: OnceCell::new(),
        };
        [
            self.job_steps.workflow_variables.as_ref(),
            &self.job_steps.job_variables,
            &step_variables,
        ]
        .into_iter()
        .any(|declared| declared.may_include(name, platform))
    }

    /// Whether an earlier step may export variables to later steps, or gives its action inputs that
    /// the file does not list.
    pub fn may_set_unlisted_variables(&self) -> bool {
        self.names()
            .first_item_with_unlisted_variables
            .is_some_and(|item| item < self.earlier_items)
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

    pub fn variable_ignoring_case(&self, name: &str) -> Option<StepEnvironmentVariable<'project>> {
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
            .get_or_init(|| names_in_job_steps(self.job_steps.document, self.job_steps.items))
    }
}

/// The step environments of each job that the occurrences of a subject have reached.
#[derive(Default)]
pub(crate) struct StepEnvironmentsOfJobs<'project> {
    by_job_id: ReadingsByKey<(DocumentId, Span), JobStepEnvironments<'project>>,
    workflow_variables: ReadingsByKey<DocumentId, DeclaredVariables<'project>>,
}

impl<'project> StepEnvironmentsOfJobs<'project> {
    pub(crate) fn before(&self, site: &StepSite<'project>) -> StepsBeforeAnExpression<'project> {
        let StepSequenceOwner::Job { workflow, job } = site.owner else {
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
        let workflow_variables =
            self.workflow_variables
                .get_or_read(site.document.id(), || DeclaredVariables {
                    document: site.document,
                    environment: workflow.environment_variables.as_ref(),
                    defaults: workflow.defaults.as_ref().map(|defaults| defaults.span),
                    names: OnceCell::new(),
                });
        let job_steps = self
            .by_job_id
            .get_or_read((site.document.id(), job.id.span), || JobStepEnvironments {
                document: site.document,
                items: items_of_job(job),
                workflow_variables,
                job_variables: variables_of_job(site.document, job),
                read: OnceCell::new(),
            });
        StepsBeforeAnExpression::EarlierStepsOfTheJob(EarlierStepEnvironments {
            job_steps,
            earlier_items,
        })
    }
}

fn variables_of_job<'project>(
    document: &'project ProjectDocument,
    job: &'project Job,
) -> DeclaredVariables<'project> {
    let (environment, defaults) = match &job.kind {
        JobKind::StepRunning(step_running) => (
            step_running.environment_variables.as_ref(),
            step_running.defaults.as_ref().map(|defaults| defaults.span),
        ),
        JobKind::ReusableWorkflowCall(_) => (None, None),
    };
    DeclaredVariables {
        document,
        environment,
        defaults,
        names: OnceCell::new(),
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

fn names_in_job_steps<'project>(
    document: &ProjectDocument,
    items: &'project [StepSequenceItem],
) -> NamesInJobSteps<'project> {
    let mut names = NamesInJobSteps::default();
    for (item, step_or_group) in items.iter().enumerate() {
        let steps = std::slice::from_ref(step_or_group);
        for step in steps_in_sequence(StepSequenceItems::WithParallelGroups(steps)) {
            names.add_step(document, item, step);
        }
    }
    names
}

impl<'project> NamesInJobSteps<'project> {
    fn add_step(&mut self, document: &ProjectDocument, item: usize, step: &'project Step) {
        if text_may_export_variables(document, step.span) {
            self.first_item_with_unlisted_variables.get_or_insert(item);
        }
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

/// Text that may export a variable to later steps: the markers of `mentionsExport` and a read of
/// `github.env`.
///
/// - the markers: [`step_local_environment.go`, line 191][markers]
/// - the `github.env` read: [`step_local_environment.go`, line 222][github-env]
///
/// [markers]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/step_local_environment.go#L191
/// [github-env]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/step_local_environment.go#L222
const EXPORT_MARKERS: [&str; 5] = [
    "github_env",
    "set-env",
    "exportvariable",
    "github.env",
    "github[",
];

/// Whether the text of a place in a file may export a variable to later steps.
fn text_may_export_variables(document: &ProjectDocument, span: Span) -> bool {
    let Some(text) = document.source().slice(span) else {
        return false;
    };
    let lower = text.to_ascii_lowercase();
    EXPORT_MARKERS.iter().any(|marker| lower.contains(marker))
}
