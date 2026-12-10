use std::collections::{BTreeMap, BTreeSet};

use actionlint_project_model::{
    ActionDeclaration, DocumentId, Project, ProjectDocument, UsesLocation, UsesResolution,
    UsesSiteId,
};
use actionlint_workflow_model::{
    CacheMode, Job, JobKind, Permissions, Spanned, StepExecution, TriggerConfiguration,
    TriggerEvent, TriggerEventName, UsesSpecification, Workflow, WorkflowCallConfiguration,
    WorkflowCallInputType,
};

use crate::step_sites::StepSite;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkflowCallSite<'project> {
    pub document: &'project ProjectDocument,
    pub workflow: &'project Workflow,
    pub job: &'project Job,
    pub uses: &'project UsesSpecification,
}

impl WorkflowCallSite<'_> {
    pub fn location(&self) -> UsesLocation {
        UsesLocation {
            document: self.document.id(),
            span: self.uses.occurrence_span(),
        }
    }

    pub fn site_id(&self) -> UsesSiteId {
        UsesSiteId::job(self.document.id(), self.uses)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PermissionGrant<'project> {
    Declared(&'project Permissions),
    Undetermined,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CacheModeGrant<'project> {
    Declared(&'project Spanned<CacheMode>),
    Unrestricted,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CallerGrants<'project> {
    pub permissions: PermissionGrant<'project>,
    pub cache_mode: CacheModeGrant<'project>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowInvocation<'project> {
    pub granted: CallerGrants<'project>,
    pub called_through: Vec<UsesLocation>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CallableInput<'project> {
    pub name: &'project Spanned<String>,
    pub required: bool,
    pub input_type: Option<WorkflowCallInputType>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CallableSecret<'project> {
    pub name: &'project Spanned<String>,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallableInterface<'project> {
    pub inputs: Vec<CallableInput<'project>>,
    pub secrets: Vec<CallableSecret<'project>>,
    pub outputs: Vec<&'project Spanned<String>>,
}

pub(crate) struct CallGraph {
    action_callers: BTreeMap<DocumentId, Vec<usize>>,
    workflow_callers: BTreeMap<DocumentId, Vec<(DocumentId, usize)>>,
    workflow_callees: BTreeMap<DocumentId, BTreeSet<DocumentId>>,
}

impl CallGraph {
    pub(crate) fn new(project: &Project, step_sites: &[StepSite<'_>]) -> Self {
        let mut action_callers: BTreeMap<DocumentId, Vec<usize>> = BTreeMap::new();
        for (index, site) in step_sites.iter().enumerate() {
            let StepExecution::UsesAction(uses_step) = &site.step.execution else {
                continue;
            };
            let Some(uses) = &uses_step.uses else {
                continue;
            };
            let id = UsesSiteId::step(site.document.id(), uses);
            let Some(UsesResolution::Action(action)) = project.uses_resolution(id) else {
                continue;
            };
            if let Some(ActionDeclaration::ManifestFile { manifest }) =
                project.action(action).map(|action| &action.declaration)
            {
                action_callers.entry(*manifest).or_default().push(index);
            }
        }
        let mut workflow_callers: BTreeMap<DocumentId, Vec<(DocumentId, usize)>> = BTreeMap::new();
        let mut workflow_callees: BTreeMap<DocumentId, BTreeSet<DocumentId>> = BTreeMap::new();
        for document in project.documents() {
            for (index, call) in workflow_call_sites_of(document).into_iter().enumerate() {
                let Some(UsesResolution::ReusableWorkflow(callee)) =
                    project.uses_resolution(call.site_id())
                else {
                    continue;
                };
                workflow_callers
                    .entry(callee)
                    .or_default()
                    .push((document.id(), index));
                workflow_callees
                    .entry(document.id())
                    .or_default()
                    .insert(callee);
            }
        }
        Self {
            action_callers,
            workflow_callers,
            workflow_callees,
        }
    }

    pub(crate) fn action_caller_indices(&self, manifest: DocumentId) -> &[usize] {
        self.action_callers
            .get(&manifest)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn workflow_callers(&self, callee: DocumentId) -> &[(DocumentId, usize)] {
        self.workflow_callers
            .get(&callee)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn deepest_call_chain_to(&self, workflow: DocumentId) -> Vec<(DocumentId, usize)> {
        self.deepest_call_chain_within(workflow, &mut BTreeSet::new(), &mut BTreeMap::new())
    }

    fn deepest_call_chain_within(
        &self,
        workflow: DocumentId,
        visiting: &mut BTreeSet<DocumentId>,
        known_chains: &mut BTreeMap<DocumentId, Vec<(DocumentId, usize)>>,
    ) -> Vec<(DocumentId, usize)> {
        if let Some(chain) = known_chains.get(&workflow) {
            return chain.clone();
        }
        if !visiting.insert(workflow) {
            return Vec::new();
        }
        let mut deepest: Vec<(DocumentId, usize)> = Vec::new();
        for call in self.workflow_callers(workflow) {
            let mut chain = self.deepest_call_chain_within(call.0, visiting, known_chains);
            chain.push(*call);
            if chain.len() > deepest.len() {
                deepest = chain;
            }
        }
        visiting.remove(&workflow);
        known_chains.insert(workflow, deepest.clone());
        deepest
    }

    pub(crate) fn reaches(&self, from: DocumentId, target: DocumentId) -> bool {
        let mut visited = BTreeSet::new();
        let mut pending = vec![from];
        while let Some(document) = pending.pop() {
            if document == target {
                return true;
            }
            if !visited.insert(document) {
                continue;
            }
            if let Some(callees) = self.workflow_callees.get(&document) {
                pending.extend(callees.iter().copied());
            }
        }
        false
    }
}

pub fn workflow_call_sites_of(document: &ProjectDocument) -> Vec<WorkflowCallSite<'_>> {
    let Some(workflow) = document.workflow() else {
        return Vec::new();
    };
    workflow
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .filter_map(|job| match &job.kind {
            JobKind::ReusableWorkflowCall(call) => {
                call.uses.as_ref().map(|uses| WorkflowCallSite {
                    document,
                    workflow,
                    job,
                    uses,
                })
            }
            JobKind::StepRunning(_) => None,
        })
        .collect()
}

pub fn workflow_call_configuration(workflow: &Workflow) -> Option<WorkflowCallTrigger<'_>> {
    workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .find(|trigger| trigger.event.value == TriggerEventName::Known(TriggerEvent::WorkflowCall))
        .map(|trigger| WorkflowCallTrigger {
            configuration: match &trigger.configuration {
                TriggerConfiguration::WorkflowCall(configuration) => Some(configuration),
                TriggerConfiguration::Unconfigured
                | TriggerConfiguration::Unreadable
                | TriggerConfiguration::Webhook(_)
                | TriggerConfiguration::Schedule(_)
                | TriggerConfiguration::WorkflowDispatch(_)
                | TriggerConfiguration::RepositoryDispatch(_) => None,
            },
        })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkflowCallTrigger<'project> {
    pub configuration: Option<&'project WorkflowCallConfiguration>,
}

impl<'project> WorkflowCallTrigger<'project> {
    pub fn interface(&self) -> CallableInterface<'project> {
        let Some(configuration) = self.configuration else {
            return CallableInterface {
                inputs: Vec::new(),
                secrets: Vec::new(),
                outputs: Vec::new(),
            };
        };
        CallableInterface {
            inputs: configuration
                .inputs
                .iter()
                .flat_map(|section| &section.declarations)
                .map(|input| CallableInput {
                    name: &input.name,
                    // The language services require a value for an input marked required,
                    // whatever its default, and skip an input without a type.
                    //
                    // - Required input: [`inputs.ts`, lines 26 to 29][required-input]
                    // - Input without a type: [`inputs.ts`, lines 19 to 23][untyped-input]
                    //
                    // [required-input]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/job/inputs.ts#L26-L29
                    // [untyped-input]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/job/inputs.ts#L19-L23
                    required: input.input_type.is_some()
                        && input
                            .required
                            .as_ref()
                            .is_some_and(|required| required.value),
                    input_type: input.input_type.as_ref().map(|input_type| input_type.value),
                })
                .collect(),
            secrets: configuration
                .secrets
                .iter()
                .flat_map(|section| &section.declarations)
                .map(|secret| CallableSecret {
                    name: &secret.name,
                    required: secret
                        .required
                        .as_ref()
                        .is_some_and(|required| required.value),
                })
                .collect(),
            outputs: configuration
                .outputs
                .iter()
                .flat_map(|section| &section.declarations)
                .map(|output| &output.name)
                .collect(),
        }
    }
}

pub(crate) fn starts_from_events(workflow: &Workflow) -> bool {
    workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .any(|trigger| trigger.event.value != TriggerEventName::Known(TriggerEvent::WorkflowCall))
}

fn effective_permissions<'project>(
    workflow: &'project Workflow,
    job: &'project Job,
    invocation: PermissionGrant<'project>,
) -> PermissionGrant<'project> {
    job.permissions
        .as_ref()
        .or(workflow.permissions.as_ref())
        .map_or(invocation, PermissionGrant::Declared)
}

pub(crate) fn effective_caller_grants<'project>(
    workflow: &'project Workflow,
    job: &'project Job,
    invocation: CallerGrants<'project>,
) -> CallerGrants<'project> {
    CallerGrants {
        permissions: effective_permissions(workflow, job, invocation.permissions),
        cache_mode: job
            .cache_mode
            .as_ref()
            .or(workflow.cache_mode.as_ref())
            .map_or(invocation.cache_mode, CacheModeGrant::Declared),
    }
}

pub(crate) fn merge_invocation<Facts: PartialEq>(
    invocations: &mut Vec<(Facts, Vec<UsesLocation>)>,
    facts: Facts,
    called_through: Vec<UsesLocation>,
) {
    match invocations.iter_mut().find(|(known, _)| *known == facts) {
        Some((_, known_through)) => {
            known_through.extend(called_through);
            known_through.sort_unstable();
            known_through.dedup();
        }
        None => invocations.push((facts, called_through)),
    }
}
