use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::Workflow;

use crate::context::Scope;
use crate::subject::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};
use crate::subjects::document_iteration::{workflow_scope, workflows_of};

pub struct WorkflowFile;

pub(crate) fn occurrence_without_context<'project, S>(
    view: S::View<'project>,
    scope: Scope<'project>,
) -> Occurrence<'project, S>
where
    S: Subject<
            Inherited<'project> = NothingInherited,
            Preceding<'project> = NothingPrecedes,
            Callee<'project> = NotACallSite,
        >,
{
    Occurrence {
        view,
        scope,
        inherited: NothingInherited,
        preceding: NothingPrecedes,
        callee: NotACallSite,
        called_through: Vec::new(),
    }
}

impl Subject for WorkflowFile {
    type View<'project> = &'project Workflow;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "WorkflowFile";
    const OCCURS_IN: &'static str = "every workflow file";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        workflows_of(facts.project())
            .map(|(document, workflow)| {
                occurrence_without_context(workflow, workflow_scope(document, workflow))
            })
            .collect()
    }
}
