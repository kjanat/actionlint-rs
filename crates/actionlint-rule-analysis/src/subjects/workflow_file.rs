use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::Workflow;

use crate::rule_interface::Scope;
use crate::rule_interface::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};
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
    Occurrence::new(view, scope, NothingInherited, NothingPrecedes, NotACallSite)
}

impl Subject for WorkflowFile {
    type View<'project> = &'project Workflow;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "WorkflowFile";
    const OCCURS_IN: &'static str = "every workflow file";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        workflows_of(call_graph.project())
            .map(|(document, workflow)| {
                occurrence_without_context(workflow, workflow_scope(document, workflow))
            })
            .collect()
    }
}
