use std::collections::BTreeSet;
use std::rc::Rc;

use crate::documents::DocumentId;
use crate::expressions::typed::TypedProjectExpressions;
use crate::project::Project;
use crate::project_graph::ProjectCallGraph;

pub struct CallGraphAndTypedExpressions<'project> {
    call_graph: Rc<ProjectCallGraph<'project>>,
    expressions: TypedProjectExpressions<'project>,
}

impl<'project> CallGraphAndTypedExpressions<'project> {
    pub fn new(project: &'project Project) -> Self {
        Self::of_call_graph(ProjectCallGraph::new(project))
    }

    /// The call graph and the expressions of a project in which each of these workflows is invoked
    /// as it is when its file is checked alone.
    pub fn with_workflows_checked_alone(
        project: &'project Project,
        workflows_checked_alone: BTreeSet<DocumentId>,
    ) -> Self {
        Self::of_call_graph(ProjectCallGraph::with_workflows_checked_alone(
            project,
            workflows_checked_alone,
        ))
    }

    fn of_call_graph(call_graph: ProjectCallGraph<'project>) -> Self {
        Self {
            expressions: TypedProjectExpressions::with_matrices(
                call_graph.project(),
                Rc::clone(call_graph.matrices_of_jobs()),
            ),
            call_graph: Rc::new(call_graph),
        }
    }

    pub fn shared_call_graph(&self) -> Rc<ProjectCallGraph<'project>> {
        Rc::clone(&self.call_graph)
    }

    pub fn call_graph(&self) -> &ProjectCallGraph<'project> {
        &self.call_graph
    }

    pub fn expressions(&self) -> &TypedProjectExpressions<'project> {
        &self.expressions
    }
}
