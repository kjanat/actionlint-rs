use actionlint_github_actions_expressions::constant_evaluation::{
    ConstantValue, evaluate_constant,
};
use actionlint_github_actions_expressions::runner_values::{
    StringConversion, convert_to_predicate_string,
};
use actionlint_workflow_documents::model::{
    ActionHost, Container, Defaults, Job, JobKind, RunDefaults, Step, StepExecution,
    StepRunningJob, StepSequenceItem, StepSequenceItems, StepSequenceOwner, Templated,
    TemplatedMappingEntry, UsesActionStep, UsesReference, Workflow,
};
use actionlint_workflow_documents::model_queries::{
    RunnerHosting, RunnerPlatform, StaticCondition, runner_knowledge_of_job, static_condition,
};

use crate::inherited_environment::InheritedEnvironment;
use crate::project_call_graph::StepSequenceInvocation;
use crate::step_shells::{PossibleStepShell, StepShellPlace, possible_step_shells};
use crate::step_sites::{StepPosition, StepSite};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingOrigin {
    Step,
    JobDefaults,
    WorkflowDefaults,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EffectiveShell<'project> {
    Selected {
        selection: &'project Templated<String>,
        origin: SettingOrigin,
    },
    Default(DefaultShell),
    Undetermined(UndeterminedShell),
}

/// The shell of a script for which the workflow and the action name none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultShell {
    OfTheRunner { platform: RunnerPlatform },
    OfTheJobContainer,
    OfTheRunnerOrTheJobContainer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UndeterminedShell {
    CompositeStepWithoutShell,
    RunDefaultsWrittenAsExpression,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobContainerUse {
    RunsOnTheRunner,
    RunsInAContainer,
    Undetermined,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EffectiveWorkingDirectory<'project> {
    Selected {
        directory: &'project Templated<String>,
        origin: SettingOrigin,
    },
    Workspace,
    Undetermined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceCheckout {
    NothingCheckedOut,
    UnmodifiedCheckoutOfProjectRepository,
    Undetermined,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum RunDefault<'project> {
    Absent,
    Selected {
        value: &'project Templated<String>,
        origin: SettingOrigin,
    },
    Undetermined,
}

impl<'project> StepSite<'project> {
    pub fn effective_shell(&self) -> EffectiveShell<'project> {
        if let StepExecution::RunScript(run) = &self.step.execution
            && let Some(shell) = &run.shell
        {
            return EffectiveShell::Selected {
                selection: shell,
                origin: SettingOrigin::Step,
            };
        }
        // A composite run step without `shell` fails to load.
        //
        // - [`action_yaml.json`, line 136][composite-shell-required]
        //
        // [composite-shell-required]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/action_yaml.json#L136
        let StepSequenceOwner::Job { workflow, job } = self.owner else {
            return EffectiveShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell);
        };
        match run_default_of_job(workflow, job, |run| run.shell.as_ref()) {
            RunDefault::Absent => EffectiveShell::Default(default_shell_of_job(job)),
            RunDefault::Selected { value, origin } => EffectiveShell::Selected {
                selection: value,
                origin,
            },
            RunDefault::Undetermined => {
                EffectiveShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression)
            }
        }
    }

    pub fn possible_shells(
        &self,
        invocation: &StepSequenceInvocation<'project>,
    ) -> Vec<PossibleStepShell> {
        let place = match self.owner {
            StepSequenceOwner::Job { job, .. } => StepShellPlace::JobStep { job },
            StepSequenceOwner::CompositeAction { .. } => StepShellPlace::CompositeActionStep {
                default_shell: invocation.default_shell,
            },
        };
        possible_step_shells(
            self.effective_shell(),
            invocation.runner.platform,
            invocation.shell_program_lookup(),
            place,
        )
    }

    pub fn effective_working_directory(&self) -> EffectiveWorkingDirectory<'project> {
        if let StepExecution::RunScript(run) = &self.step.execution
            && let Some(directory) = &run.working_directory
        {
            return EffectiveWorkingDirectory::Selected {
                directory,
                origin: SettingOrigin::Step,
            };
        }
        // Composite steps skip job defaults.
        //
        // - [`ScriptHandler.cs`, line 159][composite-skips-defaults]
        //
        // [composite-skips-defaults]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L159
        let StepSequenceOwner::Job { workflow, job } = self.owner else {
            return EffectiveWorkingDirectory::Workspace;
        };
        match run_default_of_job(workflow, job, |run| run.working_directory.as_ref()) {
            RunDefault::Absent => EffectiveWorkingDirectory::Workspace,
            RunDefault::Selected { value, origin } => EffectiveWorkingDirectory::Selected {
                directory: value,
                origin,
            },
            RunDefault::Undetermined => EffectiveWorkingDirectory::Undetermined,
        }
    }

    pub fn inherited_environment(
        &self,
        invocation: &StepSequenceInvocation<'project>,
    ) -> InheritedEnvironment<'project> {
        let mut environment = invocation.environment.clone();
        if let Some(block) = self.step.environment_variables() {
            match &mut environment {
                InheritedEnvironment::Known { blocks }
                | InheritedEnvironment::IncludesUnknownCallerEnvironment { blocks } => {
                    blocks.push(block);
                }
            }
        }
        environment
    }

    pub fn workspace_before(
        &self,
        invocation: &StepSequenceInvocation<'project>,
    ) -> WorkspaceCheckout {
        let StepPosition::Sequential { earlier } = self.position else {
            return WorkspaceCheckout::Undetermined;
        };
        let earlier_steps: Vec<&Step> = match earlier {
            StepSequenceItems::StepsOnly(steps) => steps.iter().collect(),
            StepSequenceItems::WithParallelGroups(items) => {
                let mut steps = Vec::new();
                for item in items {
                    match item {
                        StepSequenceItem::Step(step) => steps.push(step.as_ref()),
                        StepSequenceItem::Parallel(_) => return WorkspaceCheckout::Undetermined,
                    }
                }
                steps
            }
        };
        earlier_steps
            .into_iter()
            .fold(invocation.workspace_at_start, |workspace, step| {
                self.workspace_after(step, workspace, invocation)
            })
    }

    pub(crate) fn workspace_when_caller_runs(
        &self,
        caller_invocation: &StepSequenceInvocation<'project>,
    ) -> WorkspaceCheckout {
        let StepExecution::UsesAction(uses_step) = &self.step.execution else {
            return WorkspaceCheckout::Undetermined;
        };
        let skipped =
            static_condition(uses_step.condition.as_ref()) == StaticCondition::ConstantFalse;
        let in_background = uses_step
            .background
            .as_ref()
            .is_some_and(|background| background.value);
        if skipped || in_background {
            return WorkspaceCheckout::Undetermined;
        }
        self.workspace_before(caller_invocation)
    }

    fn workspace_after(
        &self,
        step: &'project Step,
        workspace: WorkspaceCheckout,
        invocation: &StepSequenceInvocation<'project>,
    ) -> WorkspaceCheckout {
        let (condition, background) = match &step.execution {
            StepExecution::RunScript(run) => (run.condition.as_ref(), run.background.as_ref()),
            StepExecution::UsesAction(uses_step) => {
                (uses_step.condition.as_ref(), uses_step.background.as_ref())
            }
            StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_) => return workspace,
            StepExecution::Ambiguous(_) | StepExecution::Undetermined => {
                return WorkspaceCheckout::Undetermined;
            }
        };
        if workspace == WorkspaceCheckout::NothingCheckedOut
            && let StepExecution::UsesAction(uses_step) = &step.execution
            && uses_step
                .uses
                .as_ref()
                .is_some_and(|uses| matches!(uses.reference, UsesReference::Workspace { .. }))
        {
            // The runner finds no action in an empty workspace and runs no code of the step.
            return WorkspaceCheckout::NothingCheckedOut;
        }
        let condition = static_condition(condition);
        if condition == StaticCondition::ConstantFalse {
            return workspace;
        }
        if background.is_some_and(|background| background.value) {
            return WorkspaceCheckout::Undetermined;
        }
        let StepExecution::UsesAction(uses_step) = &step.execution else {
            return WorkspaceCheckout::Undetermined;
        };
        let checkout_site = StepSite { step, ..*self };
        let completes = matches!(
            condition,
            StaticCondition::Absent | StaticCondition::ConstantTrue
        ) && continue_on_error_is_off(step);
        let unmodified_checkout = workspace != WorkspaceCheckout::Undetermined
            && completes
            && checks_out_project_repository_unmodified(uses_step)
            && !checkout_site
                .inherited_environment(invocation)
                .may_alter_git_checkout();
        if unmodified_checkout {
            WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
        } else {
            WorkspaceCheckout::Undetermined
        }
    }
}

pub(crate) fn initial_workspace_of_job(job: &Job) -> WorkspaceCheckout {
    let JobKind::StepRunning(step_running) = &job.kind else {
        return WorkspaceCheckout::Undetermined;
    };
    let hosted = runner_knowledge_of_job(job).hosting == RunnerHosting::GitHubHosted;
    if !hosted || runs_in_containers(step_running) {
        WorkspaceCheckout::Undetermined
    } else {
        WorkspaceCheckout::NothingCheckedOut
    }
}

/// A `run` mapping in the `defaults` of a job replaces the one of the workflow as a whole, also
/// when it is empty.
///
/// ```yaml
/// defaults:
///   run:
///     shell: sh
/// jobs:
///   probe:
///     defaults:
///       run:
///         working-directory: .  # the steps ran under `bash -e {0}`
/// ```
///
/// - a job `defaults.run` without `shell`: [run 51732678262][without-shell]
/// - a job `defaults.run` without `working-directory`: [run 51735184956][without-directory]
/// - a job `defaults.run: {}`: [run 51735185065][empty-run]
/// - a job `defaults: {}`, which keeps the workflow defaults: [run 51735184849][empty-defaults]
/// - the runner clears its run defaults for each `run` mapping: [`JobExtension.cs`, line 284][clear]
///
/// [without-shell]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678262
/// [without-directory]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184956
/// [empty-run]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185065
/// [empty-defaults]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184849
/// [clear]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/JobExtension.cs#L284
fn run_default_of_job<'project>(
    workflow: &'project Workflow,
    job: &'project Job,
    pick: impl Fn(&'project RunDefaults) -> Option<&'project Templated<String>>,
) -> RunDefault<'project> {
    let job_defaults = match &job.kind {
        JobKind::StepRunning(step_running) => step_running.defaults.as_ref(),
        JobKind::ReusableWorkflowCall(_) => None,
    };
    let run_of = |defaults: Option<&'project Defaults>| defaults?.run.as_ref();
    let (run, origin) = match (run_of(job_defaults), run_of(workflow.defaults.as_ref())) {
        (Some(run), _) => (run, SettingOrigin::JobDefaults),
        (None, Some(run)) => (run, SettingOrigin::WorkflowDefaults),
        (None, None) => return RunDefault::Absent,
    };
    match run {
        Templated::Literal(run) => pick(&run.value).map_or(RunDefault::Absent, |value| {
            RunDefault::Selected { value, origin }
        }),
        Templated::SingleExpression(_) | Templated::Interpolated(_) => RunDefault::Undetermined,
    }
}

/// A job container runs a script without a shell through `sh`.
///
/// - The default shell `sh`: [`ScriptHandler.cs`, line 200][default-shell]
/// - The container runs `sh` by name: [`ScriptHandler.cs`, line 303][container-shell]
/// - A container with bash: [run 51732678343][container-with-bash]
///
/// [default-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L200
/// [container-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L303
/// [container-with-bash]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678343
pub(crate) fn default_shell_of_job(job: &Job) -> DefaultShell {
    match job_container_use(job) {
        JobContainerUse::RunsOnTheRunner => DefaultShell::OfTheRunner {
            platform: runner_knowledge_of_job(job).platform,
        },
        JobContainerUse::RunsInAContainer => DefaultShell::OfTheJobContainer,
        JobContainerUse::Undetermined => DefaultShell::OfTheRunnerOrTheJobContainer,
    }
}

/// GitHub runs a job with `container: ''` on the runner.
fn job_container_use(job: &Job) -> JobContainerUse {
    let JobKind::StepRunning(step_running) = &job.kind else {
        return JobContainerUse::Undetermined;
    };
    let Some(container) = &step_running.container else {
        return JobContainerUse::RunsOnTheRunner;
    };
    let image = match container {
        Templated::Literal(container) => match &container.value {
            Container::Image(image) => image.as_str(),
            Container::Configured(configured) => match &configured.image {
                Some(Templated::Literal(image)) => image.value.as_str(),
                Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) | None => {
                    return JobContainerUse::Undetermined;
                }
            },
        },
        Templated::SingleExpression(_) | Templated::Interpolated(_) => {
            return JobContainerUse::Undetermined;
        }
    };
    if image.trim().is_empty() {
        JobContainerUse::RunsOnTheRunner
    } else {
        JobContainerUse::RunsInAContainer
    }
}

fn runs_in_containers(job: &StepRunningJob) -> bool {
    job.container.is_some() || job.services.is_some()
}

fn continue_on_error_is_off(step: &Step) -> bool {
    match &step.continue_on_error {
        None => true,
        Some(value) => value.literal() == Some(&false),
    }
}

/// What a step that uses `actions/checkout` puts into the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepCheckout {
    NoCheckoutAction,
    /// The repository of the project at the revision of the run, in the directory that the
    /// constant `path` input names, or at the workspace root when `path` is absent or empty.
    ProjectRepository {
        path: String,
    },
    /// Another repository, another revision or inputs without a constant value, in the directory
    /// that `path` names when the `path` input is constant.
    OtherOrUndetermined {
        path: Option<String>,
    },
}

/// The accepted inputs follow `ExecutableChecker.checkout` in the Go implementation.
///
/// - [`executable-bit-execution.go`, line 192][checkout]
///
/// [checkout]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/executable-bit-execution.go#L192
pub fn step_checkout(uses_step: &UsesActionStep) -> StepCheckout {
    let Some(UsesReference::Repository(reference)) =
        uses_step.uses.as_ref().map(|uses| &uses.reference)
    else {
        return StepCheckout::NoCheckoutAction;
    };
    let is_checkout_action = reference.host == ActionHost::DefaultHost
        && reference.owner.eq_ignore_ascii_case("actions")
        && reference.repository.eq_ignore_ascii_case("checkout")
        && reference.subpath.is_none()
        && reference
            .git_ref
            .as_deref()
            .is_some_and(|git_ref| !git_ref.is_empty());
    if !is_checkout_action {
        return StepCheckout::NoCheckoutAction;
    }
    let Some(inputs) = &uses_step.inputs else {
        return StepCheckout::ProjectRepository {
            path: String::new(),
        };
    };
    let Templated::Literal(inputs) = inputs else {
        return StepCheckout::OtherOrUndetermined { path: None };
    };
    let mut path = Some(String::new());
    let mut project_repository = true;
    for entry in &inputs.value.entries {
        let TemplatedMappingEntry::Named { name, value } = entry else {
            return StepCheckout::OtherOrUndetermined { path: None };
        };
        let name = name.value.to_ascii_lowercase();
        let text = constant_input_text(value);
        let text = text.as_deref().map(str::trim);
        match name.as_str() {
            "repository" | "ref" | "sparse-checkout" | "github-server-url" => {
                project_repository &= text == Some("");
            }
            "path" => path = text.map(str::to_owned),
            "clean" => {
                project_repository &=
                    text.is_some_and(|text| text.is_empty() || text.eq_ignore_ascii_case("true"));
            }
            _ => {}
        }
    }
    match path {
        Some(path) if project_repository => StepCheckout::ProjectRepository { path },
        path => StepCheckout::OtherOrUndetermined { path },
    }
}

pub(crate) fn checks_out_project_repository_unmodified(uses_step: &UsesActionStep) -> bool {
    matches!(step_checkout(uses_step), StepCheckout::ProjectRepository { path } if path.is_empty())
}

/// An input value written as text, or as one expression with a constant result.
fn constant_input_text(value: &Templated<String>) -> Option<String> {
    match value {
        Templated::Literal(text) => Some(text.value.clone()),
        Templated::SingleExpression(expression) => {
            match evaluate_constant(&expression.expression) {
                ConstantValue::Known(constant) => match convert_to_predicate_string(&constant) {
                    StringConversion::Determined(text) => Some(text),
                    StringConversion::Undetermined => None,
                },
                ConstantValue::DependsOnRuntime => None,
            }
        }
        Templated::Interpolated(_) => None,
    }
}
