use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use actionlint_expression_semantics::ValueType;
use actionlint_project_model::{
    DocumentId, DocumentOrigin, Project, ProjectDocument, StepReference, UsesLocation,
};
use actionlint_workflow_model::{
    ActionHost, Container, Defaults, EmbeddedExpression, EnvironmentVariables, Job, JobKind,
    ReusableWorkflowCallJob, RunDefaults, Spanned, Step, StepExecution, StepRunningJob,
    StepSequenceItem, StepSequenceItems, StepSequenceOwner, Templated, TemplatedMappingEntry,
    TriggerEvent, TriggerEventName, UsesActionStep, UsesReference, Workflow,
};

use crate::call_graph::{
    CacheModeGrant, CallGraph, CallerGrants, PermissionGrant, WorkflowCallSite, WorkflowInvocation,
    effective_caller_grants, merge_invocation, starts_from_events, workflow_call_sites_of,
};

const GRANTS_OF_A_WORKFLOW_STARTED_BY_EVENTS: CallerGrants<'static> = CallerGrants {
    permissions: PermissionGrant::Undetermined,
    cache_mode: CacheModeGrant::Unrestricted,
};

use crate::expression_occurrences::{
    CollectedExpressions, ConditionOccurrence, ExpressionMeaning, ExpressionOccurrence,
    collect_expressions,
};
use crate::inherited_environment::InheritedEnvironment;
use crate::runner_knowledge::{
    RunnerHosting, RunnerKnowledge, RunnerOperatingSystem, RunnerPlatform, runner_knowledge_of_job,
    runner_operating_system_of_job,
};
use crate::static_conditions::{StaticCondition, static_condition};
use crate::step_sites::{StepPosition, StepSite, index_step_sites};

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

#[derive(Debug, Clone, PartialEq)]
pub struct StepSequenceInvocation<'project> {
    pub runner: RunnerKnowledge,
    pub operating_system: RunnerOperatingSystem,
    pub environment: InheritedEnvironment<'project>,
    pub workspace_at_start: WorkspaceCheckout,
    pub called_through: Vec<UsesLocation>,
}

#[derive(Debug, Clone, PartialEq)]
struct StepSequenceFacts<'project> {
    runner: RunnerKnowledge,
    operating_system: RunnerOperatingSystem,
    environment: InheritedEnvironment<'project>,
    workspace_at_start: WorkspaceCheckout,
}

impl<'project> StepSequenceFacts<'project> {
    fn called_through(self, called_through: Vec<UsesLocation>) -> StepSequenceInvocation<'project> {
        StepSequenceInvocation {
            runner: self.runner,
            operating_system: self.operating_system,
            environment: self.environment,
            workspace_at_start: self.workspace_at_start,
            called_through,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionInputValue<'project> {
    pub name: &'project Spanned<String>,
    pub expression: &'project EmbeddedExpression,
    pub value_type: ValueType,
}

pub struct SemanticFacts<'project> {
    project: &'project Project,
    step_sites: Vec<StepSite<'project>>,
    call_graph: CallGraph,
    composite_invocations: RefCell<BTreeMap<DocumentId, Vec<StepSequenceInvocation<'project>>>>,
    workflow_invocations: RefCell<BTreeMap<DocumentId, Vec<WorkflowInvocation<'project>>>>,
    expressions: OnceCell<CollectedExpressions<'project>>,
}

impl<'project> SemanticFacts<'project> {
    pub fn new(project: &'project Project) -> Self {
        let step_sites = index_step_sites(project);
        let call_graph = CallGraph::new(project, &step_sites);
        Self {
            project,
            step_sites,
            call_graph,
            composite_invocations: RefCell::new(BTreeMap::new()),
            workflow_invocations: RefCell::new(BTreeMap::new()),
            expressions: OnceCell::new(),
        }
    }

    pub fn expression_occurrences(&self) -> &[ExpressionOccurrence<'project>] {
        &self.collected_expressions().expressions
    }

    pub fn condition_occurrences(&self) -> &[ConditionOccurrence<'project>] {
        &self.collected_expressions().conditions
    }

    pub fn expression_input_values_of_call(
        &self,
        call: &'project ReusableWorkflowCallJob,
    ) -> Vec<ExpressionInputValue<'project>> {
        let entries = call.inputs.iter().flat_map(|inputs| &inputs.entries);
        entries
            .filter_map(|entry| {
                let TemplatedMappingEntry::Named {
                    name,
                    value: Templated::SingleExpression(expression),
                } = entry
                else {
                    return None;
                };
                let expression: &'project EmbeddedExpression = expression;
                let occurrence = self
                    .expression_occurrences()
                    .iter()
                    .find(|occurrence| std::ptr::eq(occurrence.expression, expression))?;
                let ExpressionMeaning::Analyzed(analysis) = &occurrence.meaning else {
                    return None;
                };
                analysis.problems.is_empty().then(|| ExpressionInputValue {
                    name,
                    expression,
                    value_type: analysis.value_type.clone(),
                })
            })
            .collect()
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

    pub fn composite_callers(&self, document: &ProjectDocument) -> Vec<StepSite<'project>> {
        self.call_graph
            .action_caller_indices(document.id())
            .iter()
            .filter_map(|index| self.step_sites.get(*index).copied())
            .collect()
    }

    pub fn step_sequence_invocations(
        &self,
        document: &ProjectDocument,
        owner: StepSequenceOwner<'project>,
    ) -> Vec<StepSequenceInvocation<'project>> {
        match owner {
            StepSequenceOwner::Job { workflow, job } => {
                vec![job_invocation(workflow, job)]
            }
            StepSequenceOwner::CompositeAction { .. } => {
                if let Some(known) = self.composite_invocations.borrow().get(&document.id()) {
                    return known.clone();
                }
                let mut invocations =
                    self.composite_invocations_within(document, &mut BTreeSet::new());
                if invocations.is_empty() {
                    invocations.push(invocation_by_unknown_caller());
                }
                self.composite_invocations
                    .borrow_mut()
                    .insert(document.id(), invocations.clone());
                invocations
            }
        }
    }

    fn composite_invocations_within(
        &self,
        document: &ProjectDocument,
        visiting: &mut BTreeSet<DocumentId>,
    ) -> Vec<StepSequenceInvocation<'project>> {
        let callers = self.composite_callers(document);
        if callers.is_empty() {
            return vec![invocation_by_unknown_caller()];
        }
        if !visiting.insert(document.id()) {
            return Vec::new();
        }
        let mut merged: Vec<(StepSequenceFacts<'project>, Vec<UsesLocation>)> = Vec::new();
        for caller in callers {
            let caller_invocations = match caller.owner {
                StepSequenceOwner::Job { workflow, job } => {
                    vec![job_invocation(workflow, job)]
                }
                StepSequenceOwner::CompositeAction { .. } => {
                    self.composite_invocations_within(caller.document, visiting)
                }
            };
            let Some(location) = uses_location_of_step(&caller) else {
                continue;
            };
            for caller_invocation in caller_invocations {
                let facts = StepSequenceFacts {
                    runner: caller_invocation.runner,
                    operating_system: caller_invocation.operating_system,
                    environment: self.inherited_environment(&caller, &caller_invocation),
                    workspace_at_start: self
                        .workspace_when_caller_runs(&caller, &caller_invocation),
                };
                let mut called_through = caller_invocation.called_through;
                called_through.push(location);
                merge_invocation(&mut merged, facts, called_through);
            }
        }
        visiting.remove(&document.id());
        merged
            .into_iter()
            .map(|(facts, called_through)| facts.called_through(called_through))
            .collect()
    }

    pub fn workflow_call_sites(&self) -> Vec<WorkflowCallSite<'project>> {
        self.project
            .documents()
            .iter()
            .flat_map(workflow_call_sites_of)
            .collect()
    }

    pub fn workflow_invocations(
        &self,
        document: &ProjectDocument,
    ) -> Vec<WorkflowInvocation<'project>> {
        if let Some(known) = self.workflow_invocations.borrow().get(&document.id()) {
            return known.clone();
        }
        let mut invocations = self.workflow_invocations_within(document, &mut BTreeSet::new());
        if invocations.is_empty() {
            invocations.push(WorkflowInvocation {
                granted: GRANTS_OF_A_WORKFLOW_STARTED_BY_EVENTS,
                called_through: Vec::new(),
            });
        }
        self.workflow_invocations
            .borrow_mut()
            .insert(document.id(), invocations.clone());
        invocations
    }

    fn workflow_invocations_within(
        &self,
        document: &ProjectDocument,
        visiting: &mut BTreeSet<DocumentId>,
    ) -> Vec<WorkflowInvocation<'project>> {
        let callers = self.call_graph.workflow_callers(document.id());
        let mut merged: Vec<(CallerGrants<'project>, Vec<UsesLocation>)> = Vec::new();
        let starts_by_itself = document.workflow().is_none_or(starts_from_events);
        if starts_by_itself || callers.is_empty() {
            merged.push((GRANTS_OF_A_WORKFLOW_STARTED_BY_EVENTS, Vec::new()));
        }
        if !callers.is_empty() && visiting.insert(document.id()) {
            for (caller_document, index) in callers {
                let Some(caller_document) = self.project.document(*caller_document) else {
                    continue;
                };
                let Some(call) = workflow_call_sites_of(caller_document).get(*index).copied()
                else {
                    continue;
                };
                for caller_invocation in self.workflow_invocations_within(caller_document, visiting)
                {
                    let grant =
                        effective_caller_grants(call.workflow, call.job, caller_invocation.granted);
                    let mut called_through = caller_invocation.called_through;
                    called_through.push(call.location());
                    merge_invocation(&mut merged, grant, called_through);
                }
            }
            visiting.remove(&document.id());
        }
        merged
            .into_iter()
            .map(|(granted, called_through)| WorkflowInvocation {
                granted,
                called_through,
            })
            .collect()
    }

    pub fn calls_from_project_files_reaching(&self, document: DocumentId) -> Vec<UsesLocation> {
        let mut calls = Vec::new();
        let mut visited = BTreeSet::new();
        let mut pending = vec![document];
        while let Some(callee) = pending.pop() {
            if !visited.insert(callee) {
                continue;
            }
            let step_calls = self
                .call_graph
                .action_caller_indices(callee)
                .iter()
                .filter_map(|index| self.step_sites.get(*index))
                .filter_map(uses_location_of_step);
            let job_calls =
                self.call_graph
                    .workflow_callers(callee)
                    .iter()
                    .filter_map(|(caller, index)| {
                        let caller = self.project.document(*caller)?;
                        workflow_call_sites_of(caller)
                            .get(*index)
                            .map(WorkflowCallSite::location)
                    });
            for call in step_calls.chain(job_calls) {
                let from_project_file = self
                    .project
                    .document(call.document)
                    .is_some_and(|caller| caller.origin() == DocumentOrigin::ProjectFile);
                if from_project_file {
                    calls.push(call);
                } else {
                    pending.push(call.document);
                }
            }
        }
        calls.sort_unstable();
        calls.dedup();
        calls
    }

    pub fn deepest_call_chain_to_workflow(&self, workflow: DocumentId) -> Vec<UsesLocation> {
        self.call_graph
            .deepest_call_chain_to(workflow)
            .into_iter()
            .filter_map(|(caller, index)| {
                let caller = self.project.document(caller)?;
                workflow_call_sites_of(caller)
                    .get(index)
                    .map(WorkflowCallSite::location)
            })
            .collect()
    }

    pub fn workflow_call_returns_to_caller(&self, caller: DocumentId, callee: DocumentId) -> bool {
        self.call_graph.reaches(callee, caller)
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
        // A composite run step without `shell` fails to load.
        //
        // - [`action_yaml.json`, line 136][composite-shell-required]
        //
        // [composite-shell-required]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/action_yaml.json#L136
        let StepSequenceOwner::Job { workflow, job } = site.owner else {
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
        // Composite steps skip job defaults.
        //
        // - [`ScriptHandler.cs`, line 159][composite-skips-defaults]
        //
        // [composite-skips-defaults]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L159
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
        invocation: &StepSequenceInvocation<'project>,
    ) -> InheritedEnvironment<'project> {
        let mut environment = invocation.environment.clone();
        if let Some(block) = step_environment(site.step) {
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
        site: &StepSite<'project>,
        invocation: &StepSequenceInvocation<'project>,
    ) -> WorkspaceCheckout {
        let StepPosition::Sequential { earlier } = site.position else {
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
                self.workspace_after(site, step, workspace, invocation)
            })
    }

    fn workspace_when_caller_runs(
        &self,
        caller: &StepSite<'project>,
        caller_invocation: &StepSequenceInvocation<'project>,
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
        self.workspace_before(caller, caller_invocation)
    }

    fn workspace_after(
        &self,
        site: &StepSite<'project>,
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
                .inherited_environment(&checkout_site, invocation)
                .may_alter_git_checkout();
        if unmodified_checkout {
            WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
        } else {
            WorkspaceCheckout::Undetermined
        }
    }
}

fn job_invocation<'project>(
    workflow: &'project Workflow,
    job: &'project Job,
) -> StepSequenceInvocation<'project> {
    let job_environment = match &job.kind {
        JobKind::StepRunning(step_running) => step_running.environment_variables.as_ref(),
        JobKind::ReusableWorkflowCall(_) => None,
    };
    StepSequenceInvocation {
        runner: runner_knowledge_of_job(job),
        operating_system: runner_operating_system_of_job(job),
        environment: InheritedEnvironment::Known {
            blocks: workflow
                .environment_variables
                .iter()
                .chain(job_environment)
                .collect(),
        },
        workspace_at_start: initial_workspace_of_job(workflow, job),
        called_through: Vec::new(),
    }
}

fn invocation_by_unknown_caller<'project>() -> StepSequenceInvocation<'project> {
    StepSequenceInvocation {
        runner: RunnerKnowledge::UNDETERMINED,
        operating_system: RunnerOperatingSystem::Undetermined,
        environment: InheritedEnvironment::IncludesUnknownCallerEnvironment { blocks: Vec::new() },
        workspace_at_start: WorkspaceCheckout::Undetermined,
        called_through: Vec::new(),
    }
}

fn uses_location_of_step(site: &StepSite<'_>) -> Option<UsesLocation> {
    let StepExecution::UsesAction(uses_step) = &site.step.execution else {
        return None;
    };
    uses_step.uses.as_ref().map(|uses| UsesLocation {
        document: site.document.id(),
        span: uses.occurrence_span(),
    })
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

/// GitHub ran a job with `container: ''` on the runner.
///
/// - `container: ''` on a job: the workflow ran
///   ([probe file][job-container-empty-string], [run][job-container-empty-string-run])
///
/// [job-container-empty-string]: https://github.com/kjanat/actionlint-rs/blob/84cdb1bc0eac4c2c31a6bd154bfd6fda2cc127fd/.github/workflows/probe-job-container-empty-string.yml
/// [job-container-empty-string-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48080443371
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

/// The accepted inputs follow `ExecutableChecker.checkout` in the Go implementation.
///
/// - [`executable-bit-execution.go`, line 192][checkout]
///
/// [checkout]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/executable-bit-execution.go#L192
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
