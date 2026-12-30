use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::rc::Rc;

use actionlint_diagnostics::source_text::Span;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::Workflow;
use actionlint_workflow::model_queries::RunnerKnowledge;
use actionlint_workflow::model_queries::RunnerOperatingSystem;
use actionlint_workflow::model_queries::UndeterminedRunnerPlatform;
use actionlint_workflow::model_queries::runner_knowledge_of_job;
use actionlint_workflow::model_queries::runner_operating_system_of_job;

use crate::DocumentId;
use crate::DocumentOrigin;
use crate::Project;
use crate::ProjectDocument;
use crate::StepReference;
use crate::UsesLocation;
use crate::call_graph::CacheModeGrant;
use crate::call_graph::CallArgument;
use crate::call_graph::CallEdges;
use crate::call_graph::CallerGrants;
use crate::call_graph::MergedInvocations;
use crate::call_graph::PermissionGrant;
use crate::call_graph::WorkflowCallSite;
use crate::call_graph::WorkflowInvocation;
use crate::call_graph::effective_caller_grants;
use crate::call_graph::workflow_call_sites_of;
use crate::environment::EnvironmentBlock;
use crate::environment::InheritedEnvironment;
use crate::matrices::MatricesOfJobs;
use crate::readings::ReadingsByKey;
use crate::settings::DefaultShell;
use crate::settings::WorkspaceCheckout;
use crate::settings::default_shell_of_job;
use crate::settings::initial_workspace_of_job;
use crate::shells::PossibleStepShell;
use crate::shells::ShellProgramLookup;
use crate::step_sites::StepSite;
use crate::step_sites::index_step_sites;
use crate::workspaces::WorkspacesBeforeSteps;

const EVENT_START_GRANTS: CallerGrants<'static> = CallerGrants {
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
        let workflow_environment = workflow
            .environment_variables
            .as_ref()
            .map(|variables| Rc::new(EnvironmentBlock::new(variables)));
        job_invocation(workflow_environment, job)
    }

    pub fn shell_program_lookup(&self) -> ShellProgramLookup {
        ShellProgramLookup::of(self.operating_system, self.default_shell)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct CallerSettings<'project> {
    runner: RunnerKnowledge,
    operating_system: RunnerOperatingSystem,
    default_shell: DefaultShell,
    environment: InheritedEnvironment<'project>,
    workspace_at_start: WorkspaceCheckout,
}

impl<'project> CallerSettings<'project> {
    fn into_invocation(
        self,
        called_through: Vec<UsesLocation>,
    ) -> StepSequenceInvocation<'project> {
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

impl CallArgument for CallerSettings<'_> {
    fn places(&self) -> Vec<Span> {
        self.environment
            .blocks()
            .iter()
            .map(|block| block.variables().span())
            .collect()
    }
}

/// The invocations of each document whose walk over its callers no call cycle cut short. Every walk
/// finds the same ones.
type CompleteInvocations<Invocation> = RefCell<BTreeMap<DocumentId, Rc<Vec<Invocation>>>>;

pub struct ProjectCallGraph<'project> {
    project: &'project Project,
    step_sites: Vec<StepSite<'project>>,
    edges: CallEdges,
    workflow_call_sites: BTreeMap<DocumentId, Vec<WorkflowCallSite<'project>>>,
    workflow_environments: ReadingsByKey<DocumentId, EnvironmentBlock<'project>>,
    /// The invocation of the steps of each job, by the place of its id.
    job_invocations: ReadingsByKey<(DocumentId, Span), StepSequenceInvocation<'project>>,
    matrices_of_jobs: Rc<MatricesOfJobs<'project>>,
    composite_invocations: RefCell<BTreeMap<DocumentId, Vec<StepSequenceInvocation<'project>>>>,
    workflow_invocations: RefCell<BTreeMap<DocumentId, Vec<WorkflowInvocation<'project>>>>,
    complete_composite_invocations: CompleteInvocations<StepSequenceInvocation<'project>>,
    complete_workflow_invocations: CompleteInvocations<WorkflowInvocation<'project>>,
    workflows_checked_alone: BTreeSet<DocumentId>,
    environments: std::cell::OnceCell<crate::StepEnvironments<'project>>,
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
            workflow_call_sites: project
                .documents()
                .iter()
                .map(|document| (document.id(), workflow_call_sites_of(document)))
                .collect(),
            workflow_environments: ReadingsByKey::default(),
            job_invocations: ReadingsByKey::default(),
            matrices_of_jobs: Rc::default(),
            composite_invocations: RefCell::new(BTreeMap::new()),
            workflow_invocations: RefCell::new(BTreeMap::new()),
            complete_composite_invocations: CompleteInvocations::default(),
            complete_workflow_invocations: CompleteInvocations::default(),
            workflows_checked_alone,
            environments: std::cell::OnceCell::new(),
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

    /// The matrices that everything with this call graph shares.
    pub fn matrices_of_jobs(&self) -> &Rc<MatricesOfJobs<'project>> {
        &self.matrices_of_jobs
    }

    pub fn step_site(&self, reference: StepReference) -> Option<StepSite<'project>> {
        self.project
            .document(reference.document)?
            .first_step_at(reference.step_span)
    }

    pub(crate) fn sites_in_execution_order(&self) -> impl Iterator<Item = StepSite<'project>> + '_ {
        self.step_sites.iter().copied()
    }

    pub fn step_environments(&self) -> &crate::StepEnvironments<'project> {
        self.environments.get_or_init(|| {
            crate::StepEnvironments::build(self, &crate::shells::CustomShells::default())
        })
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
                vec![self.invocation_of_job(document, workflow, job)]
            }
            StepSequenceOwner::CompositeAction { .. } => {
                if let Some(known) = self.composite_invocations.borrow().get(&document.id()) {
                    return known.clone();
                }
                let (invocations, _) =
                    self.composite_invocations_within(document, &mut BTreeSet::new());
                let mut invocations = Rc::unwrap_or_clone(invocations);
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

    fn invocation_of_job(
        &self,
        document: &ProjectDocument,
        workflow: &'project Workflow,
        job: &'project Job,
    ) -> StepSequenceInvocation<'project> {
        let invocation = self
            .job_invocations
            .get_or_read((document.id(), job.id.span), || {
                let workflow_environment =
                    workflow.environment_variables.as_ref().map(|variables| {
                        self.workflow_environments
                            .get_or_read(document.id(), || EnvironmentBlock::new(variables))
                    });
                job_invocation(workflow_environment, job)
            });
        invocation.as_ref().clone()
    }

    /// The shells under which GitHub can run the script of a step in one of its invocations.
    pub fn possible_shells_in_invocation(
        &self,
        site: &StepSite<'project>,
        invocation: &StepSequenceInvocation<'project>,
    ) -> Vec<PossibleStepShell> {
        site.possible_shells(invocation, &self.matrices_of_jobs)
    }

    /// The shells under which GitHub can run the script of a step in any of its invocations.
    pub fn possible_shells_of_step(&self, site: &StepSite<'project>) -> Vec<PossibleStepShell> {
        let mut shells: Vec<PossibleStepShell> = Vec::new();
        for invocation in self.step_sequence_invocations(site.document, site.owner) {
            for shell in self.possible_shells_in_invocation(site, &invocation) {
                if !shells.contains(&shell) {
                    shells.push(shell);
                }
            }
        }
        shells
    }

    /// Returns the invocations and whether a call cycle cut the walk short. `visiting` holds
    /// the documents on the current call path.
    fn composite_invocations_within(
        &self,
        document: &ProjectDocument,
        visiting: &mut BTreeSet<DocumentId>,
    ) -> (Rc<Vec<StepSequenceInvocation<'project>>>, bool) {
        if let Some(complete) = self
            .complete_composite_invocations
            .borrow()
            .get(&document.id())
        {
            return (Rc::clone(complete), false);
        }
        let callers = self.composite_callers(document);
        if callers.is_empty() {
            return (Rc::new(vec![invocation_by_unknown_caller()]), false);
        }
        if !visiting.insert(document.id()) {
            return (Rc::default(), true);
        }
        let mut cut_short = false;
        let mut merged: MergedInvocations<CallerSettings<'project>> = MergedInvocations::default();
        for caller in callers {
            let caller_invocations = match caller.owner {
                StepSequenceOwner::Job { workflow, job } => {
                    vec![self.invocation_of_job(caller.document, workflow, job)]
                }
                StepSequenceOwner::CompositeAction { .. } => {
                    let (invocations, caller_cut_short) =
                        self.composite_invocations_within(caller.document, visiting);
                    cut_short |= caller_cut_short;
                    Rc::unwrap_or_clone(invocations)
                }
            };
            let Some(location) = uses_location_of_step(&caller) else {
                continue;
            };
            for caller_invocation in caller_invocations {
                let given = CallerSettings {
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
                merged.add(given, called_through);
            }
        }
        visiting.remove(&document.id());
        let invocations: Rc<Vec<StepSequenceInvocation<'project>>> = Rc::new(
            merged
                .into_invocations()
                .map(|(given, called_through)| given.into_invocation(called_through))
                .collect(),
        );
        if !cut_short {
            self.complete_composite_invocations
                .borrow_mut()
                .insert(document.id(), Rc::clone(&invocations));
        }
        (invocations, cut_short)
    }

    pub fn workflow_call_sites(&self) -> Vec<WorkflowCallSite<'project>> {
        self.project
            .documents()
            .iter()
            .filter_map(|document| self.workflow_call_sites.get(&document.id()))
            .flatten()
            .copied()
            .collect()
    }

    fn workflow_call_site(
        &self,
        caller: DocumentId,
        index: usize,
    ) -> Option<WorkflowCallSite<'project>> {
        self.workflow_call_sites.get(&caller)?.get(index).copied()
    }

    pub fn workflow_invocations(
        &self,
        document: &ProjectDocument,
    ) -> Vec<WorkflowInvocation<'project>> {
        if let Some(known) = self.workflow_invocations.borrow().get(&document.id()) {
            return known.clone();
        }
        let (invocations, _) = self.workflow_invocations_within(document, &mut BTreeSet::new());
        let mut invocations = Rc::unwrap_or_clone(invocations);
        if invocations.is_empty() {
            invocations.push(WorkflowInvocation {
                granted: EVENT_START_GRANTS,
                called_through: Vec::new(),
            });
        }
        self.workflow_invocations
            .borrow_mut()
            .insert(document.id(), invocations.clone());
        invocations
    }

    /// Returns the invocations and whether a call cycle cut the walk short. `visiting` holds
    /// the documents on the current call path.
    fn workflow_invocations_within(
        &self,
        document: &ProjectDocument,
        visiting: &mut BTreeSet<DocumentId>,
    ) -> (Rc<Vec<WorkflowInvocation<'project>>>, bool) {
        if let Some(complete) = self
            .complete_workflow_invocations
            .borrow()
            .get(&document.id())
        {
            return (Rc::clone(complete), false);
        }
        let mut cut_short = false;
        let callers = self.callers_that_invoke(document.id());
        let mut merged: MergedInvocations<CallerGrants<'project>> = MergedInvocations::default();
        let starts_by_itself = document
            .workflow()
            .is_none_or(Workflow::starts_from_an_event_other_than_workflow_call);
        if starts_by_itself || callers.is_empty() {
            merged.add(EVENT_START_GRANTS, Vec::new());
        }
        if !callers.is_empty() && !visiting.insert(document.id()) {
            cut_short = true;
        } else if !callers.is_empty() {
            for (caller_document, index) in callers {
                let Some(caller_document) = self.project.document(*caller_document) else {
                    continue;
                };
                let Some(call) = self.workflow_call_site(caller_document.id(), *index) else {
                    continue;
                };
                let (caller_invocations, caller_cut_short) =
                    self.workflow_invocations_within(caller_document, visiting);
                cut_short |= caller_cut_short;
                for caller_invocation in Rc::unwrap_or_clone(caller_invocations) {
                    let grant =
                        effective_caller_grants(call.workflow, call.job, caller_invocation.granted);
                    let mut called_through = caller_invocation.called_through;
                    called_through.push(call.location());
                    merged.add(grant, called_through);
                }
            }
            visiting.remove(&document.id());
        }
        let invocations: Rc<Vec<WorkflowInvocation<'project>>> = Rc::new(
            merged
                .into_invocations()
                .map(|(granted, called_through)| WorkflowInvocation {
                    granted,
                    called_through,
                })
                .collect(),
        );
        if !cut_short {
            self.complete_workflow_invocations
                .borrow_mut()
                .insert(document.id(), Rc::clone(&invocations));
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
            let job_calls = self
                .edges
                .workflow_callers(callee)
                .iter()
                .filter_map(|(caller, index)| self.workflow_call_site(*caller, *index))
                .map(|call| call.location());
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
            .filter_map(|(caller, index)| self.workflow_call_site(caller, index))
            .map(|call| call.location())
            .collect()
    }

    pub fn workflow_call_returns_to_caller(&self, caller: DocumentId, callee: DocumentId) -> bool {
        self.edges.reaches(callee, caller)
    }
}

fn job_invocation<'project>(
    workflow_environment: Option<Rc<EnvironmentBlock<'project>>>,
    job: &'project Job,
) -> StepSequenceInvocation<'project> {
    let job_environment = match &job.kind {
        JobKind::StepRunning(step_running) => step_running.environment_variables.as_ref(),
        JobKind::ReusableWorkflowCall(_) => None,
    };
    StepSequenceInvocation {
        runner: runner_knowledge_of_job(job),
        operating_system: runner_operating_system_of_job(job),
        default_shell: default_shell_of_job(job),
        environment: InheritedEnvironment::Known {
            blocks: workflow_environment
                .into_iter()
                .chain(job_environment.map(|variables| Rc::new(EnvironmentBlock::new(variables))))
                .collect(),
        },
        workspace_at_start: initial_workspace_of_job(job),
        called_through: Vec::new(),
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

pub(crate) fn uses_location_of_step(site: &StepSite<'_>) -> Option<UsesLocation> {
    let StepExecution::UsesAction(uses_step) = &site.step.execution else {
        return None;
    };
    uses_step.uses.as_ref().map(|uses| UsesLocation {
        document: site.document.id(),
        span: uses.occurrence_span(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Action;
    use crate::ActionDeclaration;
    use crate::ActionId;
    use crate::ActionIdentity;
    use crate::DocumentRole;
    use crate::ProjectBuilder;
    use crate::UsesResolution;
    use actionlint_workflow::model::DocumentKind;

    fn add_workflow(builder: &mut ProjectBuilder, name: &str, text: &str) -> DocumentId {
        builder
            .add_document(
                format!(".github/workflows/{name}.yml"),
                text,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap()
    }

    fn add_action(builder: &mut ProjectBuilder, name: &str, text: &str) -> (DocumentId, ActionId) {
        let manifest = builder
            .add_document(
                format!("{name}/action.yml"),
                text,
                DocumentKind::ActionManifest,
                DocumentRole::ActionReferencedByUses,
            )
            .unwrap();
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: name.to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        (manifest, action)
    }

    #[test]
    fn inner_file_walk_reuses_outer_file_invocations() {
        let mut builder = ProjectBuilder::new();
        add_workflow(
            &mut builder,
            "ci",
            include_str!("fixtures/calls-of-an-outer-action-and-an-outer-workflow-workflow.yml"),
        );
        let outer_workflow = add_workflow(
            &mut builder,
            "outer",
            include_str!("fixtures/outer-workflow-that-calls-the-inner-workflow-workflow.yml"),
        );
        let inner_workflow = add_workflow(
            &mut builder,
            "inner",
            include_str!("fixtures/inner-workflow-with-one-script-workflow.yml"),
        );
        let (outer_manifest, outer_action) = add_action(
            &mut builder,
            "outer",
            include_str!("fixtures/outer-action-that-calls-the-inner-action-action.yml"),
        );
        let (inner_manifest, inner_action) = add_action(
            &mut builder,
            "inner",
            include_str!("fixtures/inner-action-with-one-script-action.yml"),
        );
        let resolutions: Vec<_> = builder
            .uses_sites()
            .iter()
            .map(|site| {
                let resolution = match site.specification.text.value.as_str() {
                    "./outer" => UsesResolution::Action(outer_action),
                    "./inner" => UsesResolution::Action(inner_action),
                    "./.github/workflows/outer.yml" => {
                        UsesResolution::ReusableWorkflow(outer_workflow)
                    }
                    _ => UsesResolution::ReusableWorkflow(inner_workflow),
                };
                (site.id, resolution)
            })
            .collect();
        for (site, resolution) in resolutions {
            builder.resolve_uses(site, resolution).unwrap();
        }
        let project = builder.build();
        let graph = ProjectCallGraph::new(&project);
        let document = |id| project.document(id).unwrap();

        let outer_workflow_invocations = || {
            graph
                .workflow_invocations_within(document(outer_workflow), &mut BTreeSet::new())
                .0
        };
        let before = outer_workflow_invocations();
        let calls_of_the_inner_workflow: Vec<usize> = graph
            .workflow_invocations(document(inner_workflow))
            .iter()
            .map(|invocation| invocation.called_through.len())
            .collect();
        similar_asserts::assert_eq!(actual: calls_of_the_inner_workflow, expected: [2]);
        similar_asserts::assert_eq!(actual: Rc::ptr_eq(&before, &outer_workflow_invocations()), expected: true);

        let outer_action_invocations = || {
            graph
                .composite_invocations_within(document(outer_manifest), &mut BTreeSet::new())
                .0
        };
        let before = outer_action_invocations();
        let inner = document(inner_manifest);
        let calls_of_the_inner_action: Vec<usize> = graph
            .step_sequence_invocations(
                inner,
                StepSequenceOwner::CompositeAction {
                    manifest: inner.action_manifest().unwrap(),
                },
            )
            .iter()
            .map(|invocation| invocation.called_through.len())
            .collect();
        similar_asserts::assert_eq!(actual: calls_of_the_inner_action, expected: [2]);
        similar_asserts::assert_eq!(actual: Rc::ptr_eq(&before, &outer_action_invocations()), expected: true);
    }
}
