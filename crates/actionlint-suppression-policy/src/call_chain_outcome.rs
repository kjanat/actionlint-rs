use std::collections::BTreeSet;

use actionlint_diagnostic::{EvaluationPoint, Location};
use actionlint_github_actions_expressions::constant_evaluation::{
    ConstantValue, evaluate_constant,
};
use actionlint_github_actions_expressions::runner_values::{LooseJsonValue, is_truthy};
use actionlint_project_model::{
    ActionDeclaration, DocumentId, Project, UsesCaller, UsesResolution, UsesSite,
};
use actionlint_workflow_documents::model::{
    Condition, Document, EmbeddedExpression, Job, JobKind, Step, StepExecution, StepSequenceOwner,
    Templated, UsesReference, step_sequences_of, steps_in_sequence,
};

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
    let entry = sites.iter().find(|site| {
        site.location.document.source() == call.source && site.location.span == call.span
    })?;
    outcome_from(project, &sites, entry, origin, point, &mut BTreeSet::new())
}

fn outcome_from(
    project: &Project,
    sites: &[UsesSite<'_>],
    site: &UsesSite<'_>,
    origin: DocumentId,
    point: EvaluationPoint,
    visited: &mut BTreeSet<DocumentId>,
) -> Option<CallChainOutcome> {
    let this_call = outcome_of_call(project, site, point);
    let target = called_document(project, site)?;
    if target == origin {
        return Some(this_call);
    }
    if !visited.insert(target) {
        return None;
    }
    let rest = sites
        .iter()
        .filter(|next| next.id.document == target)
        .filter_map(|next| outcome_from(project, sites, next, origin, point, visited))
        .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run());
    visited.remove(&target);
    rest.map(|rest| this_call.followed_by(rest))
}

fn called_document(project: &Project, site: &UsesSite<'_>) -> Option<DocumentId> {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConditionTruth {
    AlwaysTrue,
    AlwaysFalse,
    DecidedAtRuntime,
}

fn expression_truth(expression: &EmbeddedExpression) -> ConditionTruth {
    if !expression.syntax_errors.is_empty() {
        return ConditionTruth::DecidedAtRuntime;
    }
    match evaluate_constant(&expression.expression) {
        ConstantValue::Known(value) if is_truthy(&value) => ConditionTruth::AlwaysTrue,
        ConstantValue::Known(_) => ConditionTruth::AlwaysFalse,
        ConstantValue::DependsOnRuntime => ConditionTruth::DecidedAtRuntime,
    }
}

fn condition_truth(condition: Option<&Condition>) -> ConditionTruth {
    match condition {
        None | Some(Condition::Empty { .. }) => ConditionTruth::AlwaysTrue,
        Some(
            Condition::Implicit(expression)
            | Condition::Templated(Templated::SingleExpression(expression)),
        ) => expression_truth(expression),
        Some(Condition::Templated(Templated::Literal(text))) if text.value.is_empty() => {
            ConditionTruth::AlwaysFalse
        }
        Some(Condition::Templated(Templated::Literal(_))) => ConditionTruth::AlwaysTrue,
        Some(Condition::Templated(Templated::Interpolated(_))) => ConditionTruth::DecidedAtRuntime,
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
                ConstantValue::Known(LooseJsonValue::Boolean(true)) => ConditionTruth::AlwaysTrue,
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

fn call_conditions<'project>(
    project: &'project Project,
    site: &UsesSite<'project>,
) -> Option<CallConditions<'project>> {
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
            Some(CallConditions {
                step_condition: step_condition(found),
                step_continue_on_error: found.continue_on_error.as_ref(),
                job,
            })
        }),
        UsesCaller::Job(job) => project
            .document(site.id.document)?
            .workflow()?
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .find(|candidate| candidate.span == job.job_span)
            .map(|job| CallConditions {
                step_condition: None,
                step_continue_on_error: None,
                job: Some(job),
            }),
    }
}

fn outcome_of_call(
    project: &Project,
    site: &UsesSite<'_>,
    point: EvaluationPoint,
) -> CallChainOutcome {
    let Some(mut conditions) = call_conditions(project, site) else {
        return CallChainOutcome::CallDependsOnConditionDecidedAtRuntime;
    };
    let loaded_at_job_set_up = matches!(
        site.specification.reference,
        UsesReference::Repository(_) | UsesReference::SelfRepository { .. }
    );
    if point == EvaluationPoint::ActionLoadAtTheUsingStep && loaded_at_job_set_up {
        conditions.step_condition = None;
        conditions.step_continue_on_error = None;
    }
    outcome_of_conditions(&conditions)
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
        return chain.followed_by(outcome_of_conditions(&conditions));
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
            outcome_of_conditions(&CallConditions {
                step_condition: None,
                step_continue_on_error: None,
                job: Some(job),
            })
        })
        .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run())
        .map_or(
            CallChainOutcome::CallSkippedByConstantCondition,
            |outcome| chain.followed_by(outcome),
        )
}

fn outcome_of_conditions(conditions: &CallConditions<'_>) -> CallChainOutcome {
    let job_continue_on_error = conditions.job.and_then(|job| match &job.kind {
        JobKind::StepRunning(step_running) => step_running.continue_on_error.as_ref(),
        JobKind::ReusableWorkflowCall(_) => None,
    });
    let truths = [
        condition_truth(conditions.step_condition),
        condition_truth(conditions.job.and_then(|job| job.condition.as_ref())),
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
