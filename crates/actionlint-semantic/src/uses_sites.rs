use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::Document;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::UsesOccurrenceIndex;
use actionlint_workflow_documents::model::UsesSpecification;
use actionlint_workflow_documents::model::step_sequences_of;
use actionlint_workflow_documents::model::steps_in_sequence;

use crate::actions::ActionId;
use crate::documents::DocumentId;
use crate::documents::JobReference;
use crate::documents::ProjectDocument;
use crate::documents::StepReference;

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

pub(crate) fn uses_site_of_step(document: DocumentId, step: &Step) -> Option<UsesSite<'_>> {
    let StepExecution::UsesAction(uses_step) = &step.execution else {
        return None;
    };
    let specification = uses_step.uses.as_ref()?;
    Some(UsesSite {
        id: UsesSiteId::step(document, specification),
        location: UsesLocation {
            document,
            span: specification.text.span,
        },
        specification,
        caller: UsesCaller::Step(StepReference {
            document,
            step_span: step.span,
        }),
    })
}

pub(crate) fn uses_site_of_job(document: DocumentId, job: &Job) -> Option<UsesSite<'_>> {
    let JobKind::ReusableWorkflowCall(call) = &job.kind else {
        return None;
    };
    let specification = call.uses.as_ref()?;
    Some(UsesSite {
        id: UsesSiteId::job(document, specification),
        location: UsesLocation {
            document,
            span: specification.text.span,
        },
        specification,
        caller: UsesCaller::Job(JobReference {
            document,
            job_span: job.span,
        }),
    })
}

pub(crate) fn uses_sites_of(document: &ProjectDocument) -> Vec<UsesSite<'_>> {
    let Some(model) = document.model() else {
        return Vec::new();
    };
    let id = document.id();
    let mut sites = Vec::new();
    for sequence in step_sequences_of(model) {
        sites.extend(
            steps_in_sequence(sequence.items)
                .into_iter()
                .filter_map(|step| uses_site_of_step(id, step)),
        );
    }
    if let Document::WorkflowFile(workflow) = model {
        let jobs = workflow.jobs.iter().flat_map(|jobs| &jobs.jobs);
        sites.extend(jobs.filter_map(|job| uses_site_of_job(id, job)));
    }
    sites
}
