use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;

use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::CacheMode;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Permissions;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::TriggerConfiguration;
use actionlint_workflow_documents::model::TriggerEvent;
use actionlint_workflow_documents::model::TriggerEventName;
use actionlint_workflow_documents::model::UsesSpecification;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model::WorkflowCallConfiguration;
use actionlint_workflow_documents::model::WorkflowCallInputType;

use crate::ActionDeclaration;
use crate::DocumentId;
use crate::Project;
use crate::ProjectDocument;
use crate::UsesLocation;
use crate::UsesResolution;
use crate::UsesSiteId;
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

impl GivenByACall for CallerGrants<'_> {
    fn places(&self) -> Vec<Span> {
        let permissions = match self.permissions {
            PermissionGrant::Declared(permissions) => Some(permissions.span),
            PermissionGrant::Undetermined => None,
        };
        let cache_mode = match self.cache_mode {
            CacheModeGrant::Declared(cache_mode) => Some(cache_mode.span),
            CacheModeGrant::Unrestricted => None,
        };
        permissions.into_iter().chain(cache_mode).collect()
    }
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

pub(crate) struct CallEdges {
    action_callers: BTreeMap<DocumentId, Vec<usize>>,
    workflow_callers: BTreeMap<DocumentId, Vec<(DocumentId, usize)>>,
    workflow_callees: BTreeMap<DocumentId, BTreeSet<DocumentId>>,
}

impl CallEdges {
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

/// What a call gives the file that it calls.
pub(crate) trait GivenByACall: PartialEq {
    /// The places of the text in what the call gives. Equal ones have equal places.
    fn places(&self) -> Vec<Span>;
}

const MOST_INVOCATIONS_COMPARED_ONE_BY_ONE: usize = 8;

/// What each call gives its callee, where calls that give the same are one invocation.
pub(crate) struct MergedInvocations<Given> {
    invocations: Vec<MergedInvocation<Given>>,
    /// Holds every invocation once there are too many to compare one by one.
    by_places: HashMap<Vec<Span>, Vec<usize>>,
}

struct MergedInvocation<Given> {
    given: Given,
    called_through: Vec<UsesLocation>,
    call_count: usize,
}

impl<Given> Default for MergedInvocations<Given> {
    fn default() -> Self {
        Self {
            invocations: Vec::new(),
            by_places: HashMap::new(),
        }
    }
}

impl<Given: GivenByACall> MergedInvocations<Given> {
    pub(crate) fn add(&mut self, given: Given, called_through: Vec<UsesLocation>) {
        match self.known_invocation_that_gives(&given) {
            Some(known) => {
                known.called_through.extend(called_through);
                known.call_count += 1;
            }
            None => {
                if !self.by_places.is_empty() {
                    self.by_places
                        .entry(given.places())
                        .or_default()
                        .push(self.invocations.len());
                }
                self.invocations.push(MergedInvocation {
                    given,
                    called_through,
                    call_count: 1,
                });
            }
        }
    }

    fn known_invocation_that_gives(
        &mut self,
        given: &Given,
    ) -> Option<&mut MergedInvocation<Given>> {
        if self.invocations.len() <= MOST_INVOCATIONS_COMPARED_ONE_BY_ONE {
            return self
                .invocations
                .iter_mut()
                .find(|known| known.given == *given);
        }
        if self.by_places.is_empty() {
            for (index, known) in self.invocations.iter().enumerate() {
                self.by_places
                    .entry(known.given.places())
                    .or_default()
                    .push(index);
            }
        }
        let index = self
            .by_places
            .get(&given.places())?
            .iter()
            .copied()
            .find(|index| self.invocations[*index].given == *given)?;
        self.invocations.get_mut(index)
    }

    pub(crate) fn into_invocations(self) -> impl Iterator<Item = (Given, Vec<UsesLocation>)> {
        self.invocations.into_iter().map(|mut invocation| {
            if invocation.call_count > 1 {
                invocation.called_through.sort_unstable();
                invocation.called_through.dedup();
            }
            (invocation.given, invocation.called_through)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use actionlint_diagnostics::source_text::SourceId;

    use super::*;

    fn span(start: usize) -> Span {
        Span::between_offsets_saturating(start, start + 1)
    }

    fn call_at(start: usize) -> UsesLocation {
        UsesLocation {
            document: DocumentId::new(SourceId::new(0)),
            span: span(start),
        }
    }

    struct GivenAtAPlace<'count> {
        place: usize,
        shell: &'static str,
        comparisons: &'count Cell<usize>,
    }

    impl PartialEq for GivenAtAPlace<'_> {
        fn eq(&self, other: &Self) -> bool {
            self.comparisons.set(self.comparisons.get() + 1);
            (self.place, self.shell) == (other.place, other.shell)
        }
    }

    impl GivenByACall for GivenAtAPlace<'_> {
        fn places(&self) -> Vec<Span> {
            vec![span(self.place)]
        }
    }

    #[test]
    fn calls_that_give_the_same_are_one_invocation_with_every_call_once() {
        let comparisons = Cell::new(0);
        for earlier_invocations in [0, 2 * MOST_INVOCATIONS_COMPARED_ONE_BY_ONE] {
            let given = |place, shell| GivenAtAPlace {
                place,
                shell,
                comparisons: &comparisons,
            };
            let mut merged = MergedInvocations::default();
            for earlier in 0..earlier_invocations {
                merged.add(given(100 + earlier, "sh"), vec![call_at(100)]);
            }
            for (place, shell, calls) in [
                (1, "bash", vec![call_at(9), call_at(3)]),
                (2, "bash", vec![call_at(8), call_at(4)]),
                (1, "pwsh", vec![call_at(7)]),
                (1, "bash", vec![call_at(5), call_at(3)]),
            ] {
                merged.add(given(place, shell), calls);
            }
            similar_asserts::assert_eq!(
                actual: merged
                    .into_invocations()
                    .skip(earlier_invocations)
                    .map(|(given, calls)| (given.place, given.shell, calls))
                    .collect::<Vec<_>>(),
                expected: [
                    (1, "bash", vec![call_at(3), call_at(5), call_at(9)]),
                    (2, "bash", vec![call_at(8), call_at(4)]),
                    (1, "pwsh", vec![call_at(7)]),
                ],
                "after {earlier_invocations} other invocations"
            );
        }
    }

    #[test]
    fn an_invocation_is_compared_only_with_those_at_the_same_places() {
        const PLACE_COUNT: usize = 1000;
        let comparisons = Cell::new(0);
        let mut merged = MergedInvocations::default();
        for call in 0..2 * PLACE_COUNT {
            merged.add(
                GivenAtAPlace {
                    place: call % PLACE_COUNT,
                    shell: "bash",
                    comparisons: &comparisons,
                },
                vec![call_at(call)],
            );
        }
        similar_asserts::assert_eq!(actual: merged.into_invocations().count(), expected: PLACE_COUNT);
        assert!(comparisons.get() < 2 * PLACE_COUNT, "{}", comparisons.get());
    }
}
