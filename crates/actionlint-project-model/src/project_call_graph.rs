use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use actionlint_workflow_documents::model::{
    Job, JobKind, StepExecution, StepSequenceOwner, Workflow,
};
use actionlint_workflow_documents::model_queries::{
    RunnerKnowledge, RunnerOperatingSystem, UndeterminedRunnerPlatform, runner_knowledge_of_job,
    runner_operating_system_of_job,
};

use crate::call_graph::{
    CacheModeGrant, CallEdges, CallerGrants, PermissionGrant, WorkflowCallSite, WorkflowInvocation,
    effective_caller_grants, merge_invocation, workflow_call_sites_of,
};
use crate::inherited_environment::InheritedEnvironment;
use crate::step_shells::{PossibleStepShell, ShellProgramLookup};
use crate::step_site_settings::{
    DefaultShell, WorkspaceCheckout, default_shell_of_job, initial_workspace_of_job,
};
use crate::step_sites::{StepSite, index_step_sites};
use crate::workspaces_before_steps::WorkspacesBeforeSteps;
use crate::{DocumentId, DocumentOrigin, Project, ProjectDocument, StepReference, UsesLocation};

const GRANTS_OF_A_WORKFLOW_STARTED_BY_EVENTS: CallerGrants<'static> = CallerGrants {
    permissions: PermissionGrant::Undetermined,
    cache_mode: CacheModeGrant::Unrestricted,
};

#[derive(Debug, Clone, PartialEq)]
pub struct StepSequenceInvocation<'project> {
    pub runner: RunnerKnowledge,
    pub operating_system: RunnerOperatingSystem,
    pub default_shell: DefaultShell,
    pub environment: InheritedEnvironment<'project>,
    pub workspace_at_start: WorkspaceCheckout,
    pub called_through: Vec<UsesLocation>,
}

impl<'project> StepSequenceInvocation<'project> {
    pub fn of_job(workflow: &'project Workflow, job: &'project Job) -> Self {
        let job_environment = match &job.kind {
            JobKind::StepRunning(step_running) => step_running.environment_variables.as_ref(),
            JobKind::ReusableWorkflowCall(_) => None,
        };
        Self {
            runner: runner_knowledge_of_job(job),
            operating_system: runner_operating_system_of_job(job),
            default_shell: default_shell_of_job(job),
            environment: InheritedEnvironment::Known {
                blocks: workflow
                    .environment_variables
                    .iter()
                    .chain(job_environment)
                    .collect(),
            },
            workspace_at_start: initial_workspace_of_job(job),
            called_through: Vec::new(),
        }
    }

    pub fn shell_program_lookup(&self) -> ShellProgramLookup {
        ShellProgramLookup::of(self.operating_system, self.default_shell)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct SettingsGivenByCaller<'project> {
    runner: RunnerKnowledge,
    operating_system: RunnerOperatingSystem,
    default_shell: DefaultShell,
    environment: InheritedEnvironment<'project>,
    workspace_at_start: WorkspaceCheckout,
}

impl<'project> SettingsGivenByCaller<'project> {
    fn called_through(self, called_through: Vec<UsesLocation>) -> StepSequenceInvocation<'project> {
        StepSequenceInvocation {
            runner: self.runner,
            operating_system: self.operating_system,
            default_shell: self.default_shell,
            environment: self.environment,
            workspace_at_start: self.workspace_at_start,
            called_through,
        }
    }
}

pub struct ProjectCallGraph<'project> {
    project: &'project Project,
    step_sites: Vec<StepSite<'project>>,
    edges: CallEdges,
    composite_invocations: RefCell<BTreeMap<DocumentId, Vec<StepSequenceInvocation<'project>>>>,
    workflow_invocations: RefCell<BTreeMap<DocumentId, Vec<WorkflowInvocation<'project>>>>,
    workflows_checked_alone: BTreeSet<DocumentId>,
    workspaces_before_steps: WorkspacesBeforeSteps,
}

impl<'project> ProjectCallGraph<'project> {
    pub fn new(project: &'project Project) -> Self {
        Self::with_workflows_checked_alone(project, BTreeSet::new())
    }

    /// A call graph in which each of these workflows has the invocations it has when its file is
    /// checked alone: no call of the project grants it anything or nests it.
    pub fn with_workflows_checked_alone(
        project: &'project Project,
        workflows_checked_alone: BTreeSet<DocumentId>,
    ) -> Self {
        let step_sites = index_step_sites(project);
        let edges = CallEdges::new(project, &step_sites);
        Self {
            project,
            step_sites,
            edges,
            composite_invocations: RefCell::new(BTreeMap::new()),
            workflow_invocations: RefCell::new(BTreeMap::new()),
            workflows_checked_alone,
            workspaces_before_steps: WorkspacesBeforeSteps::default(),
        }
    }

    fn callers_that_invoke(&self, workflow: DocumentId) -> &[(DocumentId, usize)] {
        if self.workflows_checked_alone.contains(&workflow) {
            &[]
        } else {
            self.edges.workflow_callers(workflow)
        }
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

    pub fn workspace_before(
        &self,
        site: &StepSite<'project>,
        invocation: &StepSequenceInvocation<'project>,
    ) -> WorkspaceCheckout {
        self.workspaces_before_steps
            .workspace_before(site, invocation)
    }

    pub fn composite_callers(&self, document: &ProjectDocument) -> Vec<StepSite<'project>> {
        self.edges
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
                vec![StepSequenceInvocation::of_job(workflow, job)]
            }
            StepSequenceOwner::CompositeAction { .. } => {
                if let Some(known) = self.composite_invocations.borrow().get(&document.id()) {
                    return known.clone();
                }
                let (mut invocations, _) =
                    self.composite_invocations_within(document, &mut InvocationWalk::default());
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

    /// The shells under which GitHub can run the script of a step in any of its invocations.
    pub fn possible_shells_of_step(&self, site: &StepSite<'project>) -> Vec<PossibleStepShell> {
        let mut shells: Vec<PossibleStepShell> = Vec::new();
        for invocation in self.step_sequence_invocations(site.document, site.owner) {
            for shell in site.possible_shells(&invocation) {
                if !shells.contains(&shell) {
                    shells.push(shell);
                }
            }
        }
        shells
    }

    /// Returns the invocations and whether a call cycle cut the walk short.
    fn composite_invocations_within(
        &self,
        document: &ProjectDocument,
        walk: &mut InvocationWalk<StepSequenceInvocation<'project>>,
    ) -> (Vec<StepSequenceInvocation<'project>>, bool) {
        if let Some(complete) = walk.complete.get(&document.id()) {
            return (complete.clone(), false);
        }
        let callers = self.composite_callers(document);
        if callers.is_empty() {
            return (vec![invocation_by_unknown_caller()], false);
        }
        if !walk.visiting.insert(document.id()) {
            return (Vec::new(), true);
        }
        let mut cut_short = false;
        let mut merged: Vec<(SettingsGivenByCaller<'project>, Vec<UsesLocation>)> = Vec::new();
        for caller in callers {
            let caller_invocations = match caller.owner {
                StepSequenceOwner::Job { workflow, job } => {
                    vec![StepSequenceInvocation::of_job(workflow, job)]
                }
                StepSequenceOwner::CompositeAction { .. } => {
                    let (invocations, caller_cut_short) =
                        self.composite_invocations_within(caller.document, walk);
                    cut_short |= caller_cut_short;
                    invocations
                }
            };
            let Some(location) = uses_location_of_step(&caller) else {
                continue;
            };
            for caller_invocation in caller_invocations {
                let given = SettingsGivenByCaller {
                    runner: caller_invocation.runner,
                    operating_system: caller_invocation.operating_system,
                    default_shell: caller_invocation.default_shell,
                    environment: caller.inherited_environment(&caller_invocation),
                    workspace_at_start: self
                        .workspaces_before_steps
                        .workspace_when_caller_runs(&caller, &caller_invocation),
                };
                let mut called_through = caller_invocation.called_through;
                called_through.push(location);
                merge_invocation(&mut merged, given, called_through);
            }
        }
        walk.visiting.remove(&document.id());
        let invocations: Vec<StepSequenceInvocation<'project>> = merged
            .into_iter()
            .map(|(given, called_through)| given.called_through(called_through))
            .collect();
        if !cut_short {
            walk.complete.insert(document.id(), invocations.clone());
        }
        (invocations, cut_short)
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
        let (mut invocations, _) =
            self.workflow_invocations_within(document, &mut InvocationWalk::default());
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

    /// Returns the invocations and whether a call cycle cut the walk short.
    fn workflow_invocations_within(
        &self,
        document: &ProjectDocument,
        walk: &mut InvocationWalk<WorkflowInvocation<'project>>,
    ) -> (Vec<WorkflowInvocation<'project>>, bool) {
        if let Some(complete) = walk.complete.get(&document.id()) {
            return (complete.clone(), false);
        }
        let mut cut_short = false;
        let callers = self.callers_that_invoke(document.id());
        let mut merged: Vec<(CallerGrants<'project>, Vec<UsesLocation>)> = Vec::new();
        let starts_by_itself = document
            .workflow()
            .is_none_or(Workflow::starts_from_an_event_other_than_workflow_call);
        if starts_by_itself || callers.is_empty() {
            merged.push((GRANTS_OF_A_WORKFLOW_STARTED_BY_EVENTS, Vec::new()));
        }
        if !callers.is_empty() && !walk.visiting.insert(document.id()) {
            cut_short = true;
        } else if !callers.is_empty() {
            for (caller_document, index) in callers {
                let Some(caller_document) = self.project.document(*caller_document) else {
                    continue;
                };
                let Some(call) = workflow_call_sites_of(caller_document).get(*index).copied()
                else {
                    continue;
                };
                let (caller_invocations, caller_cut_short) =
                    self.workflow_invocations_within(caller_document, walk);
                cut_short |= caller_cut_short;
                for caller_invocation in caller_invocations {
                    let grant =
                        effective_caller_grants(call.workflow, call.job, caller_invocation.granted);
                    let mut called_through = caller_invocation.called_through;
                    called_through.push(call.location());
                    merge_invocation(&mut merged, grant, called_through);
                }
            }
            walk.visiting.remove(&document.id());
        }
        let invocations: Vec<WorkflowInvocation<'project>> = merged
            .into_iter()
            .map(|(granted, called_through)| WorkflowInvocation {
                granted,
                called_through,
            })
            .collect();
        if !cut_short {
            walk.complete.insert(document.id(), invocations.clone());
        }
        (invocations, cut_short)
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
                .edges
                .action_caller_indices(callee)
                .iter()
                .filter_map(|index| self.step_sites.get(*index))
                .filter_map(uses_location_of_step);
            let job_calls =
                self.edges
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
        if self.workflows_checked_alone.contains(&workflow) {
            return Vec::new();
        }
        self.edges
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
        self.edges.reaches(callee, caller)
    }
}

/// The documents on the current call path, and the invocations of each document whose walk no call
/// cycle cut short.
struct InvocationWalk<Invocation> {
    visiting: BTreeSet<DocumentId>,
    complete: BTreeMap<DocumentId, Vec<Invocation>>,
}

impl<Invocation> Default for InvocationWalk<Invocation> {
    fn default() -> Self {
        Self {
            visiting: BTreeSet::new(),
            complete: BTreeMap::new(),
        }
    }
}

fn invocation_by_unknown_caller<'project>() -> StepSequenceInvocation<'project> {
    let runner = RunnerKnowledge::undetermined(
        UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller,
    );
    StepSequenceInvocation {
        runner,
        operating_system: RunnerOperatingSystem::Undetermined,
        default_shell: DefaultShell::OfTheRunner { runner },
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
