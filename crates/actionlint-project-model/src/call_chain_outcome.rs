use std::collections::BTreeSet;

use actionlint_diagnostic::Location;
use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_evaluation::{
    ConstantValue, evaluate_constant,
};
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_workflow_documents::model::{
    Condition, Document, Job, JobKind, Step, StepExecution, StepSequenceOwner, Templated,
    UsesReference, step_sequences_of, steps_in_sequence,
};
use actionlint_workflow_documents::model_queries::{
    StaticCondition, static_condition_with_known_references,
};

use crate::actions::ActionDeclaration;
use crate::documents::DocumentId;
use crate::evaluation_points::EvaluationPoint;
use crate::project::Project;
use crate::uses_sites::{UsesCaller, UsesResolution, UsesSite, UsesSiteId};
use crate::values_given_by_caller::ValuesGivenByCaller;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallChainOutcome {
    EveryCallInTheChainRuns,
    FailureToleratedByContinueOnErrorOfStep,
    FailureToleratedByContinueOnErrorOfJob,
    CallDependsOnConditionDecidedAtRuntime,
    CallSkippedByConstantCondition,
}

impl CallChainOutcome {
    fn certainty_that_the_call_fails_the_run(self) -> u8 {
        match self {
            Self::EveryCallInTheChainRuns => 4,
            Self::FailureToleratedByContinueOnErrorOfStep
            | Self::FailureToleratedByContinueOnErrorOfJob => 2,
            Self::CallDependsOnConditionDecidedAtRuntime => 1,
            Self::CallSkippedByConstantCondition => 0,
        }
    }

    fn followed_by(self, next: Self) -> Self {
        if next.certainty_that_the_call_fails_the_run()
            < self.certainty_that_the_call_fails_the_run()
        {
            next
        } else {
            self
        }
    }
}

/// A finding that GitHub reads at workflow load fails every run of its workflow. A finding at any
/// other evaluation point fails the run only when every call in the chain that reaches it runs.
pub fn caller_establishes_the_failure(point: EvaluationPoint, outcome: CallChainOutcome) -> bool {
    match (point, outcome) {
        (EvaluationPoint::WorkflowLoad, _) | (_, CallChainOutcome::EveryCallInTheChainRuns) => true,
        (
            EvaluationPoint::ActionLoadAtTheUsingStep
            | EvaluationPoint::JobSetUp
            | EvaluationPoint::StepEnvironmentOrCondition
            | EvaluationPoint::StepRun,
            CallChainOutcome::FailureToleratedByContinueOnErrorOfStep
            | CallChainOutcome::FailureToleratedByContinueOnErrorOfJob
            | CallChainOutcome::CallDependsOnConditionDecidedAtRuntime
            | CallChainOutcome::CallSkippedByConstantCondition,
        ) => false,
    }
}

/// The runner loads the manifest of a `$/` or remote action when it sets up the job, before any
/// step `if` runs, and the manifest of a `./` action when its step runs. A step that calls a `$/`
/// or remote action guards no load of a manifest in the chain behind it.
///
/// - [`ActionManager.cs`, lines 272 to 280][prepare-actions]
/// - [`ActionManifestManager.cs`, lines 504 to 507][load-manifest]
///
/// [prepare-actions]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManager.cs#L272-L280
/// [load-manifest]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManifestManager.cs#L504-L507
pub fn call_chain_outcome(
    project: &Project,
    call: Location,
    origin: DocumentId,
    point: EvaluationPoint,
) -> Option<CallChainOutcome> {
    let sites = project.uses_sites();
    ChainWalk {
        project,
        sites: &sites,
        origin,
        point,
        finding_behind_guards: None,
        inputs: InputsOfTheCall::DecideConditions,
    }
    .outcome_from(
        uses_site_of_call(&sites, call)?,
        &ValuesGivenByCaller::default(),
        &mut BTreeSet::new(),
    )
}

/// Whether the inputs of a call decide the conditions in the called file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputsOfTheCall {
    DecideConditions,
    AreLeftUnknown,
}

/// The outcome of the call chain from `call` to the document of `finding`, and through the
/// conditions there that guard the finding.
///
/// An `inputs` or `runner.os` value that the call decides takes part in each condition of the
/// called files.
pub fn outcome_of_a_finding_behind_a_call(
    project: &Project,
    call: Location,
    origin: DocumentId,
    finding: Location,
    point: EvaluationPoint,
    inputs: InputsOfTheCall,
) -> Option<CallChainOutcome> {
    let sites = project.uses_sites();
    ChainWalk {
        project,
        sites: &sites,
        origin,
        point,
        finding_behind_guards: OriginGuards::of_a_finding_at(point).map(|guards| (finding, guards)),
        inputs,
    }
    .outcome_from(
        uses_site_of_call(&sites, call)?,
        &ValuesGivenByCaller::default(),
        &mut BTreeSet::new(),
    )
}

fn uses_site_of_call<'sites, 'project>(
    sites: &'sites [UsesSite<'project>],
    call: Location,
) -> Option<&'sites UsesSite<'project>> {
    let of_this_document = || {
        sites
            .iter()
            .filter(|site| site.location.document.source() == call.source)
    };
    of_this_document()
        .find(|site| site.specification.occurrence_span() == call.span)
        .or_else(|| of_this_document().find(|site| site.location.span == call.span))
}

struct ChainWalk<'walk, 'project> {
    project: &'project Project,
    sites: &'walk [UsesSite<'project>],
    origin: DocumentId,
    point: EvaluationPoint,
    finding_behind_guards: Option<(Location, OriginGuards)>,
    inputs: InputsOfTheCall,
}

impl<'project> ChainWalk<'_, 'project> {
    fn outcome_from(
        &self,
        site: &UsesSite<'project>,
        values_of_the_caller: &ValuesGivenByCaller,
        visited: &mut BTreeSet<DocumentId>,
    ) -> Option<CallChainOutcome> {
        let this_call = outcome_of_call(self.project, site, self.point, values_of_the_caller);
        let target = called_document(self.project, site)?;
        let given = values_given_by_call(self.project, site, values_of_the_caller);
        let given = match self.inputs {
            InputsOfTheCall::DecideConditions => given,
            InputsOfTheCall::AreLeftUnknown => given.without_inputs(),
        };
        if target == self.origin {
            return Some(match self.finding_behind_guards {
                Some((finding, guards)) => outcome_through_the_guards_of_a_finding(
                    self.project,
                    this_call,
                    target,
                    finding,
                    guards,
                    &given,
                ),
                None => this_call,
            });
        }
        if !visited.insert(target) {
            return None;
        }
        let rest = self
            .sites
            .iter()
            .filter(|next| next.id.document == target)
            .filter_map(|next| self.outcome_from(next, &given, visited))
            .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run());
        visited.remove(&target);
        rest.map(|rest| this_call.followed_by(rest))
    }
}

/// A call in a file that another call reaches, with the outcome of the calls that lead to it.
#[derive(Debug, Clone, PartialEq)]
pub struct CallInsideACalledFile<'project> {
    pub site: UsesSite<'project>,
    pub outcome: CallChainOutcome,
}

/// Every call that runs behind `entry`. The walk goes on into the file that a call reaches when
/// `continues_into` says so.
pub fn calls_inside_called_files<'project>(
    project: &'project Project,
    entry: UsesSiteId,
    continues_into: &dyn Fn(&UsesSite<'project>) -> bool,
) -> Vec<CallInsideACalledFile<'project>> {
    let sites = project.uses_sites();
    let Some(entry) = sites.iter().find(|site| site.id == entry) else {
        return Vec::new();
    };
    let point = EvaluationPoint::StepRun;
    let unknown = ValuesGivenByCaller::default();
    let mut found = Vec::new();
    let mut walked: Vec<(DocumentId, ValuesGivenByCaller, CallChainOutcome)> = Vec::new();
    let mut pending = vec![(
        *entry,
        unknown.clone(),
        outcome_of_call(project, entry, point, &unknown),
    )];
    while let Some((call, values_of_the_caller, outcome)) = pending.pop() {
        let Some(target) = called_document(project, &call) else {
            continue;
        };
        let given = values_given_by_call(project, &call, &values_of_the_caller);
        let walk = (target, given, outcome);
        if walked.contains(&walk) {
            continue;
        }
        for site in sites.iter().filter(|site| site.id.document == target) {
            let outcome = outcome.followed_by(outcome_of_call(project, site, point, &walk.1));
            found.push(CallInsideACalledFile {
                site: *site,
                outcome,
            });
            if continues_into(site) {
                pending.push((*site, walk.1.clone(), outcome));
            }
        }
        walked.push(walk);
    }
    found
}

fn values_given_by_call(
    project: &Project,
    site: &UsesSite<'_>,
    values_of_the_caller: &ValuesGivenByCaller,
) -> ValuesGivenByCaller {
    let unknown = ValuesGivenByCaller::default();
    let (Some(caller), Some(target)) = (
        calling_step_or_job(project, site),
        called_document(project, site).and_then(|target| project.document(target)),
    ) else {
        return unknown;
    };
    let values_of_the_caller = caller.values_known_there(values_of_the_caller);
    match caller {
        CallingStepOrJob::Step { step, .. } => match (&step.execution, target.action_manifest()) {
            (StepExecution::UsesAction(uses), Some(manifest)) => {
                values_of_the_caller.given_to_an_action(uses.inputs.as_ref(), manifest)
            }
            _ => unknown,
        },
        CallingStepOrJob::Job(job) => match (&job.kind, target.workflow()) {
            (JobKind::ReusableWorkflowCall(call), Some(workflow)) => {
                values_of_the_caller.given_to_a_workflow(call.inputs.as_ref(), workflow)
            }
            _ => unknown,
        },
    }
}

/// The file in this project that a call reaches.
pub fn called_document(project: &Project, site: &UsesSite<'_>) -> Option<DocumentId> {
    match project.uses_resolution(site.id)? {
        UsesResolution::ReusableWorkflow(document) => Some(document),
        UsesResolution::Action(action) => match project.action(action)?.declaration {
            ActionDeclaration::ManifestFile { manifest } => Some(manifest),
            ActionDeclaration::DockerfileWithoutManifest { .. }
            | ActionDeclaration::ContainerImageInUses { .. } => None,
        },
        UsesResolution::LocalWorkflowFileMissing | UsesResolution::DependsOnCallerCheckout => None,
    }
}

fn condition_truth(condition: Option<&Condition>, values: &ValuesGivenByCaller) -> ConditionTruth {
    match static_condition_with_known_references(condition, &|path| values.known_value(path)) {
        StaticCondition::Absent | StaticCondition::ConstantTrue => ConditionTruth::AlwaysTrue,
        StaticCondition::ConstantFalse => ConditionTruth::AlwaysFalse,
        StaticCondition::DependsOnRuntime => ConditionTruth::DecidedAtRuntime,
    }
}

/// The runner reads a `continue-on-error` expression result that is no boolean as false.
fn continue_on_error_truth(continue_on_error: Option<&Templated<bool>>) -> ConditionTruth {
    match continue_on_error {
        None => ConditionTruth::AlwaysFalse,
        Some(Templated::Literal(value)) if value.value => ConditionTruth::AlwaysTrue,
        Some(Templated::Literal(_)) => ConditionTruth::AlwaysFalse,
        Some(Templated::SingleExpression(expression)) if !expression.syntax_errors.is_empty() => {
            ConditionTruth::DecidedAtRuntime
        }
        Some(Templated::SingleExpression(expression)) => {
            match evaluate_constant(&expression.expression) {
                ConstantValue::Known(RunnerExpressionValue::Boolean(true)) => {
                    ConditionTruth::AlwaysTrue
                }
                ConstantValue::Known(_) => ConditionTruth::AlwaysFalse,
                ConstantValue::DependsOnRuntime => ConditionTruth::DecidedAtRuntime,
            }
        }
        Some(Templated::Interpolated(_)) => ConditionTruth::DecidedAtRuntime,
    }
}

struct CallConditions<'model> {
    step_condition: Option<&'model Condition>,
    step_continue_on_error: Option<&'model Templated<bool>>,
    job: Option<&'model Job>,
}

#[derive(Clone, Copy)]
enum CallingStepOrJob<'project> {
    Step {
        step: &'project Step,
        job: Option<&'project Job>,
    },
    Job(&'project Job),
}

impl<'project> CallingStepOrJob<'project> {
    fn conditions(self) -> CallConditions<'project> {
        match self {
            Self::Step { step, job } => CallConditions {
                step_condition: step_condition(step),
                step_continue_on_error: step.continue_on_error.as_ref(),
                job,
            },
            Self::Job(job) => CallConditions {
                step_condition: None,
                step_continue_on_error: None,
                job: Some(job),
            },
        }
    }

    fn values_known_there(self, given_to_the_file: &ValuesGivenByCaller) -> ValuesGivenByCaller {
        let values = given_to_the_file.clone();
        match self {
            Self::Step { job: Some(job), .. } => values.on_the_runner_of(job),
            Self::Step { job: None, .. } | Self::Job(_) => values,
        }
    }
}

fn calling_step_or_job<'project>(
    project: &'project Project,
    site: &UsesSite<'_>,
) -> Option<CallingStepOrJob<'project>> {
    let model = project.document(site.id.document)?.model()?;
    match site.caller {
        UsesCaller::Step(step) => step_sequences_of(model).into_iter().find_map(|sequence| {
            let found = steps_in_sequence(sequence.items)
                .into_iter()
                .find(|candidate| candidate.span == step.step_span)?;
            let job = match sequence.owner {
                StepSequenceOwner::Job { job, .. } => Some(job),
                StepSequenceOwner::CompositeAction { .. } => None,
            };
            Some(CallingStepOrJob::Step { step: found, job })
        }),
        UsesCaller::Job(job) => project
            .document(site.id.document)?
            .workflow()?
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .find(|candidate| candidate.span == job.job_span)
            .map(CallingStepOrJob::Job),
    }
}

fn outcome_of_call(
    project: &Project,
    site: &UsesSite<'_>,
    point: EvaluationPoint,
    values_of_the_caller: &ValuesGivenByCaller,
) -> CallChainOutcome {
    let Some(caller) = calling_step_or_job(project, site) else {
        return CallChainOutcome::CallDependsOnConditionDecidedAtRuntime;
    };
    let mut conditions = caller.conditions();
    let loaded_at_job_set_up = matches!(
        site.specification.reference,
        UsesReference::Repository(_) | UsesReference::SelfRepository { .. }
    );
    if point == EvaluationPoint::ActionLoadAtTheUsingStep && loaded_at_job_set_up {
        conditions.step_condition = None;
        conditions.step_continue_on_error = None;
    }
    outcome_of_conditions(
        &conditions,
        &caller.values_known_there(values_of_the_caller),
    )
}

fn step_condition(step: &Step) -> Option<&Condition> {
    match &step.execution {
        StepExecution::UsesAction(uses) => uses.condition.as_ref(),
        StepExecution::RunScript(run) => run.condition.as_ref(),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => None,
    }
}

/// Which conditions of the code that holds a finding decide whether its failure happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginGuards {
    StepAndJob,
    JobOnly,
}

impl OriginGuards {
    /// No condition guards a finding that GitHub reads when it loads the file.
    pub fn of_a_finding_at(point: EvaluationPoint) -> Option<Self> {
        match point {
            EvaluationPoint::WorkflowLoad | EvaluationPoint::ActionLoadAtTheUsingStep => None,
            EvaluationPoint::JobSetUp | EvaluationPoint::StepEnvironmentOrCondition => {
                Some(Self::JobOnly)
            }
            EvaluationPoint::StepRun => Some(Self::StepAndJob),
        }
    }
}

/// The outcome of a call chain through the step or job that holds the finding.
///
/// The runner evaluates the `env` of a step before its `if` and fails the step on an error
/// there without applying its `continue-on-error`. An error while it evaluates the `if` fails the
/// step the same way. Only the job guards a finding whose evaluation point is a step `env` or `if`.
/// The runner evaluates the `if` of a job whatever it yields, so nothing guards a finding in it.
/// A finding in the workflow `env` or `defaults` fails the run when any job of the workflow that
/// runs steps runs. A job that calls a reusable workflow passes it no `env`. No condition guards a
/// finding at any other place outside every job.
///
/// - [`StepsRunner.cs`, lines 113 to 135][steps-runner]
/// - [`StepsRunner.cs`, lines 217 to 242][steps-runner-condition]
/// - [`CompositeActionHandler.cs`, line 293][composite-action-handler]
///
/// [steps-runner]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/StepsRunner.cs#L113-L135
/// [steps-runner-condition]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/StepsRunner.cs#L217-L242
/// [composite-action-handler]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/CompositeActionHandler.cs#L293
pub fn outcome_through_the_origin_step(
    project: &Project,
    chain: CallChainOutcome,
    origin_document: DocumentId,
    origin: Location,
    guards: OriginGuards,
) -> CallChainOutcome {
    outcome_through_the_guards_of_a_finding(
        project,
        chain,
        origin_document,
        origin,
        guards,
        &ValuesGivenByCaller::default(),
    )
}

fn outcome_through_the_guards_of_a_finding(
    project: &Project,
    chain: CallChainOutcome,
    origin_document: DocumentId,
    origin: Location,
    guards: OriginGuards,
    given: &ValuesGivenByCaller,
) -> CallChainOutcome {
    let on_the_runner_of = |job: Option<&Job>| match job {
        Some(job) => given.clone().on_the_runner_of(job),
        None => given.clone(),
    };
    let Some(model) = project
        .document(origin_document)
        .and_then(|document| document.model())
    else {
        return chain;
    };
    let holding_step = step_sequences_of(model).into_iter().find_map(|sequence| {
        let step = steps_in_sequence(sequence.items)
            .into_iter()
            .find(|step| step.span.contains_span(origin.span))?;
        let job = match sequence.owner {
            StepSequenceOwner::Job { job, .. } => Some(job),
            StepSequenceOwner::CompositeAction { .. } => None,
        };
        Some(match guards {
            OriginGuards::StepAndJob => CallConditions {
                step_condition: step_condition(step),
                step_continue_on_error: step.continue_on_error.as_ref(),
                job,
            },
            OriginGuards::JobOnly => CallConditions {
                step_condition: None,
                step_continue_on_error: None,
                job,
            },
        })
    });
    let holding_job = || {
        let Document::WorkflowFile(workflow) = model else {
            return None;
        };
        workflow
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .find(|job| job.span.contains_span(origin.span))
            .map(|job| CallConditions {
                step_condition: None,
                step_continue_on_error: None,
                job: (!job
                    .condition
                    .as_ref()
                    .is_some_and(|condition| condition.span().contains_span(origin.span)))
                .then_some(job),
            })
    };
    if let Some(conditions) = holding_step.or_else(holding_job) {
        return chain.followed_by(outcome_of_conditions(
            &conditions,
            &on_the_runner_of(conditions.job),
        ));
    }
    let Document::WorkflowFile(workflow) = model else {
        return chain;
    };
    let read_by_the_jobs_that_run_steps = [
        workflow.environment_variables.as_ref().map(Templated::span),
        workflow.defaults.as_ref().map(|defaults| defaults.span),
    ]
    .into_iter()
    .flatten()
    .any(|place| place.contains_span(origin.span));
    if !read_by_the_jobs_that_run_steps {
        return chain;
    }
    workflow
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .filter(|job| matches!(job.kind, JobKind::StepRunning(_)))
        .map(|job| {
            outcome_of_conditions(
                &CallConditions {
                    step_condition: None,
                    step_continue_on_error: None,
                    job: Some(job),
                },
                given,
            )
        })
        .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run())
        .map_or(
            CallChainOutcome::CallSkippedByConstantCondition,
            |outcome| chain.followed_by(outcome),
        )
}

fn outcome_of_conditions(
    conditions: &CallConditions<'_>,
    values: &ValuesGivenByCaller,
) -> CallChainOutcome {
    let job_continue_on_error = conditions.job.and_then(|job| match &job.kind {
        JobKind::StepRunning(step_running) => step_running.continue_on_error.as_ref(),
        JobKind::ReusableWorkflowCall(_) => None,
    });
    let truths = [
        condition_truth(conditions.step_condition, values),
        condition_truth(
            conditions.job.and_then(|job| job.condition.as_ref()),
            values,
        ),
    ];
    if truths.contains(&ConditionTruth::AlwaysFalse) {
        return CallChainOutcome::CallSkippedByConstantCondition;
    }
    if truths.contains(&ConditionTruth::DecidedAtRuntime) {
        return CallChainOutcome::CallDependsOnConditionDecidedAtRuntime;
    }
    match (
        continue_on_error_truth(conditions.step_continue_on_error),
        continue_on_error_truth(job_continue_on_error),
    ) {
        (ConditionTruth::AlwaysTrue, _) => {
            CallChainOutcome::FailureToleratedByContinueOnErrorOfStep
        }
        (_, ConditionTruth::AlwaysTrue) => CallChainOutcome::FailureToleratedByContinueOnErrorOfJob,
        (ConditionTruth::DecidedAtRuntime, _) | (_, ConditionTruth::DecidedAtRuntime) => {
            CallChainOutcome::CallDependsOnConditionDecidedAtRuntime
        }
        (ConditionTruth::AlwaysFalse, ConditionTruth::AlwaysFalse) => {
            CallChainOutcome::EveryCallInTheChainRuns
        }
    }
}
