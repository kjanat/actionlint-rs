use std::cell::OnceCell;

use actionlint_project_model::{DocumentRole, Project, ProjectDocument, StepReference};
use actionlint_workflow_model::{
    ActionHost, Container, Defaults, EnvironmentVariables, Job, JobKind, RunDefaults, Step,
    StepExecution, StepRunningJob, StepSequenceItem, StepSequenceItems, StepSequenceOwner,
    Templated, TemplatedMappingEntry, TriggerEvent, TriggerEventName, UsesActionStep,
    UsesReference, Workflow,
};

use crate::expression_occurrences::{
    CollectedExpressions, ConditionOccurrence, ExpressionOccurrence, collect_expressions,
};
use crate::inherited_environment::InheritedEnvironment;
use crate::runner_knowledge::{
    RunnerHosting, RunnerKnowledge, RunnerOperatingSystem, RunnerPlatform, runner_knowledge_of_job,
    runner_operating_system_of_job,
};
use crate::static_conditions::{StaticCondition, static_condition};
use crate::step_sites::{StepPosition, StepSite, index_step_sites};

const COMPOSITE_CALLER_DEPTH_LIMIT: usize = 16;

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
    Undetermined,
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

pub struct SemanticFacts<'project> {
    project: &'project Project,
    step_sites: Vec<StepSite<'project>>,
    expressions: OnceCell<CollectedExpressions<'project>>,
}

impl<'project> SemanticFacts<'project> {
    pub fn new(project: &'project Project) -> Self {
        Self {
            project,
            step_sites: index_step_sites(project),
            expressions: OnceCell::new(),
        }
    }

    pub fn expression_occurrences(&self) -> &[ExpressionOccurrence<'project>] {
        &self.collected_expressions().expressions
    }

    pub fn condition_occurrences(&self) -> &[ConditionOccurrence<'project>] {
        &self.collected_expressions().conditions
    }

    fn collected_expressions(&self) -> &CollectedExpressions<'project> {
        self.expressions
            .get_or_init(|| collect_expressions(self.project, &self.step_sites()))
    }

    pub fn project(&self) -> &'project Project {
        self.project
    }

    pub fn step_site(&self, reference: StepReference) -> Option<StepSite<'project>> {
        self.step_sites
            .iter()
            .find(|site| site.reference() == reference)
            .copied()
    }

    pub fn step_sites(&self) -> Vec<StepSite<'project>> {
        let mut sites: Vec<StepSite<'project>> = self.step_sites.clone();
        sites.sort_by_key(StepSite::reference);
        sites
    }

    pub fn composite_caller(&self, document: &ProjectDocument) -> Option<StepSite<'project>> {
        match document.role() {
            DocumentRole::ActionReferencedByUses { caller } => self.step_site(caller),
            DocumentRole::WorkflowInWorkflowsDirectory
            | DocumentRole::ReusableWorkflowReferencedByUses { .. }
            | DocumentRole::ActionManifestByFileName
            | DocumentRole::DeclaredByCaller(_) => None,
        }
    }

    pub fn runner_of_steps(
        &self,
        document: &ProjectDocument,
        owner: StepSequenceOwner<'_>,
    ) -> RunnerKnowledge {
        self.runner_of_steps_within(document, owner, COMPOSITE_CALLER_DEPTH_LIMIT)
    }

    pub fn runner_operating_system_of_steps(
        &self,
        document: &ProjectDocument,
        owner: StepSequenceOwner<'_>,
    ) -> RunnerOperatingSystem {
        self.runner_operating_system_within(document, owner, COMPOSITE_CALLER_DEPTH_LIMIT)
    }

    fn runner_operating_system_within(
        &self,
        document: &ProjectDocument,
        owner: StepSequenceOwner<'_>,
        remaining_depth: usize,
    ) -> RunnerOperatingSystem {
        match owner {
            StepSequenceOwner::Job { job, .. } => runner_operating_system_of_job(job),
            StepSequenceOwner::CompositeAction { .. } => {
                match (
                    self.composite_caller(document),
                    remaining_depth.checked_sub(1),
                ) {
                    (Some(caller), Some(remaining_depth)) => self.runner_operating_system_within(
                        caller.document,
                        caller.owner,
                        remaining_depth,
                    ),
                    _ => RunnerOperatingSystem::Undetermined,
                }
            }
        }
    }

    fn runner_of_steps_within(
        &self,
        document: &ProjectDocument,
        owner: StepSequenceOwner<'_>,
        remaining_depth: usize,
    ) -> RunnerKnowledge {
        match owner {
            StepSequenceOwner::Job { job, .. } => runner_knowledge_of_job(job),
            StepSequenceOwner::CompositeAction { .. } => {
                match (
                    self.composite_caller(document),
                    remaining_depth.checked_sub(1),
                ) {
                    (Some(caller), Some(remaining_depth)) => {
                        self.runner_of_steps_within(caller.document, caller.owner, remaining_depth)
                    }
                    _ => RunnerKnowledge::UNDETERMINED,
                }
            }
        }
    }

    pub fn effective_shell(&self, site: &StepSite<'project>) -> EffectiveShell<'project> {
        if let StepExecution::RunScript(run) = &site.step.execution
            && let Some(shell) = &run.shell
        {
            return EffectiveShell::Selected {
                selection: shell,
                origin: SettingOrigin::Step,
            };
        }
        // A composite run step without shell fails to load at upstream/actions-runner src/Runner.Worker/action_yaml.json:136.
        let StepSequenceOwner::Job { workflow, job } = site.owner else {
            return EffectiveShell::Undetermined;
        };
        let platform = self.runner_of_steps(site.document, site.owner).platform;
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
                DefaultValue::Undetermined => return EffectiveShell::Undetermined,
            }
        }
        // A job container runs a script without a shell through sh at upstream/actions-runner src/Runner.Worker/Handlers/ScriptHandler.cs:200 and :303.
        match job_container_use(job) {
            JobContainerUse::RunsOnTheRunner => EffectiveShell::RunnerDefault { platform },
            JobContainerUse::RunsInAContainer => EffectiveShell::JobContainerDefault,
            JobContainerUse::Undetermined => EffectiveShell::Undetermined,
        }
    }

    pub fn effective_working_directory(
        &self,
        site: &StepSite<'project>,
    ) -> EffectiveWorkingDirectory<'project> {
        if let StepExecution::RunScript(run) = &site.step.execution
            && let Some(directory) = &run.working_directory
        {
            return EffectiveWorkingDirectory::Selected {
                directory,
                origin: SettingOrigin::Step,
            };
        }
        // Composite steps skip job defaults at upstream/actions-runner src/Runner.Worker/Handlers/ScriptHandler.cs:159.
        let StepSequenceOwner::Job { workflow, job } = site.owner else {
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
        site: &StepSite<'project>,
    ) -> InheritedEnvironment<'project> {
        self.inherited_environment_within(site, COMPOSITE_CALLER_DEPTH_LIMIT)
    }

    fn inherited_environment_within(
        &self,
        site: &StepSite<'project>,
        remaining_depth: usize,
    ) -> InheritedEnvironment<'project> {
        let step_environment = step_environment(site.step);
        let mut environment = match site.owner {
            StepSequenceOwner::Job { workflow, job } => {
                let job_environment = match &job.kind {
                    JobKind::StepRunning(step_running) => {
                        step_running.environment_variables.as_ref()
                    }
                    JobKind::ReusableWorkflowCall(_) => None,
                };
                InheritedEnvironment::Known {
                    blocks: workflow
                        .environment_variables
                        .iter()
                        .chain(job_environment)
                        .collect(),
                }
            }
            StepSequenceOwner::CompositeAction { .. } => {
                match (
                    self.composite_caller(site.document),
                    remaining_depth.checked_sub(1),
                ) {
                    (Some(caller), Some(remaining_depth)) => {
                        self.inherited_environment_within(&caller, remaining_depth)
                    }
                    _ => InheritedEnvironment::IncludesUnknownCallerEnvironment {
                        blocks: Vec::new(),
                    },
                }
            }
        };
        if let Some(block) = step_environment {
            match &mut environment {
                InheritedEnvironment::Known { blocks }
                | InheritedEnvironment::IncludesUnknownCallerEnvironment { blocks } => {
                    blocks.push(block);
                }
            }
        }
        environment
    }

    pub fn workspace_before(&self, site: &StepSite<'project>) -> WorkspaceCheckout {
        self.workspace_before_within(site, COMPOSITE_CALLER_DEPTH_LIMIT)
    }

    fn workspace_before_within(
        &self,
        site: &StepSite<'project>,
        remaining_depth: usize,
    ) -> WorkspaceCheckout {
        let StepPosition::Sequential { earlier } = site.position else {
            return WorkspaceCheckout::Undetermined;
        };
        let initial = match site.owner {
            StepSequenceOwner::Job { workflow, job } => initial_workspace_of_job(workflow, job),
            StepSequenceOwner::CompositeAction { .. } => {
                match (
                    self.composite_caller(site.document),
                    remaining_depth.checked_sub(1),
                ) {
                    (Some(caller), Some(remaining_depth)) => {
                        self.workspace_when_caller_runs(&caller, remaining_depth)
                    }
                    _ => WorkspaceCheckout::Undetermined,
                }
            }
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
        earlier_steps.into_iter().fold(initial, |workspace, step| {
            self.workspace_after(site, step, workspace)
        })
    }

    fn workspace_when_caller_runs(
        &self,
        caller: &StepSite<'project>,
        remaining_depth: usize,
    ) -> WorkspaceCheckout {
        let StepExecution::UsesAction(uses_step) = &caller.step.execution else {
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
        self.workspace_before_within(caller, remaining_depth)
    }

    fn workspace_after(
        &self,
        site: &StepSite<'project>,
        step: &'project Step,
        workspace: WorkspaceCheckout,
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
        let checkout_site = StepSite { step, ..*site };
        let completes = matches!(
            condition,
            StaticCondition::Absent | StaticCondition::ConstantTrue
        ) && continue_on_error_is_off(step);
        let unmodified_checkout = workspace != WorkspaceCheckout::Undetermined
            && completes
            && checks_out_project_repository_unmodified(uses_step)
            && !self
                .inherited_environment(&checkout_site)
                .may_alter_git_checkout();
        if unmodified_checkout {
            WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
        } else {
            WorkspaceCheckout::Undetermined
        }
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

fn initial_workspace_of_job(workflow: &Workflow, job: &Job) -> WorkspaceCheckout {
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

// GitHub ran a job with container: '' on the runner in run 48080443371.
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

// The accepted inputs follow ExecutableChecker.checkout in upstream/actionlint internal/checking/rules/correctness/executable-bit-execution.go:319.
fn checks_out_project_repository_unmodified(uses_step: &UsesActionStep) -> bool {
    let Some(UsesReference::Repository(reference)) =
        uses_step.uses.as_ref().map(|uses| &uses.reference)
    else {
        return false;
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
        return false;
    }
    let Some(inputs) = &uses_step.inputs else {
        return true;
    };
    let Templated::Literal(inputs) = inputs else {
        return false;
    };
    inputs.value.entries.iter().all(|entry| match entry {
        TemplatedMappingEntry::Named { name, value } => {
            let name = name.value.to_ascii_lowercase();
            let text = value.literal().map(|text| text.trim());
            match name.as_str() {
                "repository" | "ref" | "sparse-checkout" | "github-server-url" | "path" => {
                    text == Some("")
                }
                "clean" => {
                    text.is_some_and(|text| text.is_empty() || text.eq_ignore_ascii_case("true"))
                }
                _ => true,
            }
        }
        TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
            false
        }
    })
}
