use actionlint_expression_types::{ConstantValue, evaluate_constant};
use actionlint_github_runner_compatibility::{StringConversion, convert_to_predicate_string};
use actionlint_workflow_model::{
    ActionHost, Container, Defaults, EnvironmentVariables, InheritedEnvironment, Job, JobKind,
    RunDefaults, RunnerHosting, RunnerPlatform, StaticCondition, Step, StepExecution,
    StepRunningJob, StepSequenceItem, StepSequenceItems, StepSequenceOwner, Templated,
    TemplatedMappingEntry, TriggerEvent, TriggerEventName, UsesActionStep, UsesReference, Workflow,
    runner_knowledge_of_job, static_condition,
};

use crate::project_call_graph::StepSequenceInvocation;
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
    RunnerDefault {
        platform: RunnerPlatform,
    },
    JobContainerDefault,
    Undetermined(UndeterminedShell),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UndeterminedShell {
    CompositeStepWithoutShell,
    RunDefaultsWrittenAsExpression,
    JobContainerUndetermined,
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
enum DefaultValue<'project> {
    Absent,
    Selected(&'project Templated<String>),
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
        let platform = runner_knowledge_of_job(job).platform;
        let job_defaults = match &job.kind {
            JobKind::StepRunning(step_running) => step_running.defaults.as_ref(),
            JobKind::ReusableWorkflowCall(_) => None,
        };
        let candidates = [
            (job_defaults, SettingOrigin::JobDefaults),
            (workflow.defaults.as_ref(), SettingOrigin::WorkflowDefaults),
        ];
        for (defaults, origin) in candidates {
            match run_default(defaults, |run| run.shell.as_ref()) {
                DefaultValue::Absent => {}
                DefaultValue::Selected(selection) => {
                    return EffectiveShell::Selected { selection, origin };
                }
                DefaultValue::Undetermined => {
                    return EffectiveShell::Undetermined(
                        UndeterminedShell::RunDefaultsWrittenAsExpression,
                    );
                }
            }
        }
        // A job container runs a script without a shell through `sh`.
        //
        // - The default shell `sh`: [`ScriptHandler.cs`, line 200][default-shell]
        // - The container runs `sh` by name: [`ScriptHandler.cs`, line 303][container-shell]
        //
        // [default-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L200
        // [container-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L303
        match job_container_use(job) {
            JobContainerUse::RunsOnTheRunner => EffectiveShell::RunnerDefault { platform },
            JobContainerUse::RunsInAContainer => EffectiveShell::JobContainerDefault,
            JobContainerUse::Undetermined => {
                EffectiveShell::Undetermined(UndeterminedShell::JobContainerUndetermined)
            }
        }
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
        let job_defaults = match &job.kind {
            JobKind::StepRunning(step_running) => step_running.defaults.as_ref(),
            JobKind::ReusableWorkflowCall(_) => None,
        };
        let candidates = [
            (job_defaults, SettingOrigin::JobDefaults),
            (workflow.defaults.as_ref(), SettingOrigin::WorkflowDefaults),
        ];
        for (defaults, origin) in candidates {
            match run_default(defaults, |run| run.working_directory.as_ref()) {
                DefaultValue::Absent => {}
                DefaultValue::Selected(directory) => {
                    return EffectiveWorkingDirectory::Selected { directory, origin };
                }
                DefaultValue::Undetermined => return EffectiveWorkingDirectory::Undetermined,
            }
        }
        EffectiveWorkingDirectory::Workspace
    }

    pub fn inherited_environment(
        &self,
        invocation: &StepSequenceInvocation<'project>,
    ) -> InheritedEnvironment<'project> {
        let mut environment = invocation.environment.clone();
        if let Some(block) = step_environment(self.step) {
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

pub(crate) fn initial_workspace_of_job(workflow: &Workflow, job: &Job) -> WorkspaceCheckout {
    let JobKind::StepRunning(step_running) = &job.kind else {
        return WorkspaceCheckout::Undetermined;
    };
    let called_by_other_workflows = workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .any(|trigger| trigger.event.value == TriggerEventName::Known(TriggerEvent::WorkflowCall));
    let hosted = runner_knowledge_of_job(job).hosting == RunnerHosting::GitHubHosted;
    if called_by_other_workflows || !hosted || runs_in_containers(step_running) {
        WorkspaceCheckout::Undetermined
    } else {
        WorkspaceCheckout::NothingCheckedOut
    }
}

fn run_default<'project>(
    defaults: Option<&'project Defaults>,
    pick: impl Fn(&'project RunDefaults) -> Option<&'project Templated<String>>,
) -> DefaultValue<'project> {
    let Some(run) = defaults.and_then(|defaults| defaults.run.as_ref()) else {
        return DefaultValue::Absent;
    };
    match run {
        Templated::Literal(run) => {
            pick(&run.value).map_or(DefaultValue::Absent, DefaultValue::Selected)
        }
        Templated::SingleExpression(_) | Templated::Interpolated(_) => DefaultValue::Undetermined,
    }
}

fn step_environment(step: &Step) -> Option<&Templated<EnvironmentVariables>> {
    match &step.execution {
        StepExecution::RunScript(run) => run.environment_variables.as_ref(),
        StepExecution::UsesAction(uses_step) => uses_step.environment_variables.as_ref(),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => None,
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
