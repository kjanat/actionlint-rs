use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::Condition;
use actionlint_workflow_documents::model::DeploymentEnvironment;
use actionlint_workflow_documents::model::Document;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Snapshot;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::UsesReference;
use actionlint_workflow_documents::model::Workflow;

use crate::documents::ProjectDocument;

/// Where GitHub reads the place of a finding that it rejects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EvaluationPoint {
    /// GitHub rejects the workflow file, or fails the run at startup before any job.
    WorkflowLoad,
    /// The runner loads the action manifest and fails the step that uses the action.
    ActionLoadAtTheUsingStep,
    /// The runner sets up the job and fails it before its first step.
    JobSetUp,
    /// The runner evaluates the `env` or `if` of a step and fails the step.
    StepEnvironmentOrCondition,
    /// The runner runs the step and fails it.
    StepRun,
}

/// Where GitHub reads the place of a finding at `span` that it rejects.
///
/// GitHub reads every key of a step-running job that is not listed here when it starts the run:
/// `runs-on`, `strategy`, `timeout-minutes`, `continue-on-error`, `environment`, `concurrency` and
/// the inputs and secrets of a called workflow. The runner reads the job `if`, `name`, `env`,
/// `defaults`, `container`, `services`, `outputs` and `environment.url` when it sets up the job.
/// It downloads the actions of the job, `$/` actions included, before the first step, and
/// evaluates the `env` of a step before its `if`.
///
/// - [`StepsRunner.cs`, lines 113 to 135][steps-runner]
/// - [`ActionManager.cs`, line 1544][local-action]
///
/// [steps-runner]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/StepsRunner.cs#L113-L135
/// [local-action]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1544
pub fn evaluation_point(
    document: &ProjectDocument,
    span: Span,
    rejection: GithubRejection,
) -> EvaluationPoint {
    let file_load = match document.kind() {
        DocumentKind::Workflow => EvaluationPoint::WorkflowLoad,
        DocumentKind::ActionManifest => EvaluationPoint::ActionLoadAtTheUsingStep,
    };
    match rejection {
        GithubRejection::WhenGithubLoadsTheFile => file_load,
        GithubRejection::WhereGithubEvaluatesThePlace => {
            if let Some(site) = document.first_step_around(span) {
                return evaluation_point_in_step(site.step, span);
            }
            if let Some(job) = document.first_job_around(span) {
                return evaluation_point_in_job(job, span);
            }
            match document.model() {
                Some(Document::WorkflowFile(workflow)) => {
                    evaluation_point_outside_jobs(workflow, span)
                }
                Some(Document::ActionManifestFile(_)) => EvaluationPoint::StepRun,
                None => file_load,
            }
        }
    }
}

fn evaluation_point_in_step(step: &Step, span: Span) -> EvaluationPoint {
    let (condition, environment, uses) = match &step.execution {
        StepExecution::UsesAction(uses) => (
            uses.condition.as_ref(),
            uses.environment_variables.as_ref(),
            uses.uses.as_ref(),
        ),
        StepExecution::RunScript(run) => (
            run.condition.as_ref(),
            run.environment_variables.as_ref(),
            None,
        ),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => (None, None, None),
    };
    let in_condition = condition.is_some_and(|condition| condition.span().contains_span(span));
    let in_environment =
        environment.is_some_and(|environment| environment.span().contains_span(span));
    if in_condition || in_environment {
        return EvaluationPoint::StepEnvironmentOrCondition;
    }
    let downloaded_action = uses
        .filter(|uses| uses.text.span.contains_span(span))
        .is_some_and(|uses| match &uses.reference {
            UsesReference::Repository(_)
            | UsesReference::UnresolvableRepository(_)
            | UsesReference::SelfRepository { .. }
            | UsesReference::ContainerImage { .. } => true,
            UsesReference::Workspace { .. } | UsesReference::Unknown(_) => false,
        });
    if downloaded_action {
        EvaluationPoint::JobSetUp
    } else {
        EvaluationPoint::StepRun
    }
}

fn evaluation_point_outside_jobs(workflow: &Workflow, span: Span) -> EvaluationPoint {
    let workflow_call_outputs = crate::call_graph::workflow_call_configuration(workflow)
        .and_then(|trigger| trigger.configuration)
        .and_then(|configuration| configuration.outputs.as_ref())
        .map(|outputs| outputs.span);
    let set_up_by_the_runner = [
        workflow.environment_variables.as_ref().map(Templated::span),
        workflow.defaults.as_ref().map(|defaults| defaults.span),
        workflow_call_outputs,
    ];
    if set_up_by_the_runner
        .into_iter()
        .flatten()
        .any(|place| place.contains_span(span))
    {
        EvaluationPoint::JobSetUp
    } else {
        EvaluationPoint::WorkflowLoad
    }
}

fn evaluation_point_in_job(job: &Job, span: Span) -> EvaluationPoint {
    let mut set_up_by_the_runner = vec![
        job.condition.as_ref().map(Condition::span),
        job.name.as_ref().map(Templated::span),
    ];
    if let JobKind::StepRunning(step_running) = &job.kind {
        set_up_by_the_runner.extend([
            step_running
                .environment_variables
                .as_ref()
                .map(Templated::span),
            step_running.defaults.as_ref().map(|defaults| defaults.span),
            step_running.container.as_ref().map(Templated::span),
            step_running.services.as_ref().map(Templated::span),
            step_running.outputs.as_ref().map(|outputs| outputs.span),
            step_running
                .deployment_environment
                .as_ref()
                .and_then(deployment_environment_url_span),
            step_running
                .snapshot
                .as_ref()
                .and_then(snapshot_condition_span),
        ]);
    }
    if set_up_by_the_runner
        .into_iter()
        .flatten()
        .any(|place| place.contains_span(span))
    {
        EvaluationPoint::JobSetUp
    } else {
        EvaluationPoint::WorkflowLoad
    }
}

fn deployment_environment_url_span(environment: &Templated<DeploymentEnvironment>) -> Option<Span> {
    match environment.literal()? {
        DeploymentEnvironment::Configured { url, .. } => url.as_ref().map(Templated::span),
        DeploymentEnvironment::Name(_) => None,
    }
}

fn snapshot_condition_span(snapshot: &Snapshot) -> Option<Span> {
    match snapshot {
        Snapshot::Configured { condition, .. } => condition.as_ref().map(Condition::span),
        Snapshot::ImageName(_) => None,
    }
}
