use actionlint_source_text::Span;
use actionlint_workflow_model::{
    Document, JobKind, StepExecution, UsesOccurrenceIndex, UsesSpecification,
};

use crate::actions::ActionId;
use crate::documents::{DocumentId, JobReference, ProjectDocument, StepReference};
use crate::step_sequences::{step_sequences_of, steps_in_sequence};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UsesLocation {
    pub document: DocumentId,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum InvocationKind {
    StepCallsAction,
    JobCallsReusableWorkflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UsesSiteId {
    pub document: DocumentId,
    pub occurrence: UsesOccurrenceIndex,
    pub invocation: InvocationKind,
}

impl UsesSiteId {
    pub fn step(document: DocumentId, uses: &UsesSpecification) -> Self {
        Self {
            document,
            occurrence: uses.occurrence,
            invocation: InvocationKind::StepCallsAction,
        }
    }

    pub fn job(document: DocumentId, uses: &UsesSpecification) -> Self {
        Self {
            document,
            occurrence: uses.occurrence,
            invocation: InvocationKind::JobCallsReusableWorkflow,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UsesResolution {
    Action(ActionId),
    ReusableWorkflow(DocumentId),
    LocalWorkflowFileMissing,
    DependsOnCallerCheckout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UsesCaller {
    Step(StepReference),
    Job(JobReference),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsesSite<'project> {
    pub id: UsesSiteId,
    pub location: UsesLocation,
    pub specification: &'project UsesSpecification,
    pub caller: UsesCaller,
}

pub(crate) fn uses_sites_of(document: &ProjectDocument) -> Vec<UsesSite<'_>> {
    let Some(model) = document.model() else {
        return Vec::new();
    };
    let id = document.id();
    let mut sites = Vec::new();
    for sequence in step_sequences_of(model) {
        for step in steps_in_sequence(sequence.items) {
            let StepExecution::UsesAction(uses_step) = &step.execution else {
                continue;
            };
            if let Some(specification) = &uses_step.uses {
                let location = UsesLocation {
                    document: id,
                    span: specification.text.span,
                };
                sites.push(UsesSite {
                    id: UsesSiteId::step(id, specification),
                    location,
                    specification,
                    caller: UsesCaller::Step(StepReference {
                        document: id,
                        step_span: step.span,
                    }),
                });
            }
        }
    }
    if let Document::WorkflowFile(workflow) = model {
        for job in workflow.jobs.iter().flat_map(|jobs| jobs.jobs.iter()) {
            let JobKind::ReusableWorkflowCall(call) = &job.kind else {
                continue;
            };
            if let Some(specification) = &call.uses {
                let location = UsesLocation {
                    document: id,
                    span: specification.text.span,
                };
                sites.push(UsesSite {
                    id: UsesSiteId::job(id, specification),
                    location,
                    specification,
                    caller: UsesCaller::Job(JobReference {
                        document: id,
                        job_span: job.span,
                    }),
                });
            }
        }
    }
    sites
}
