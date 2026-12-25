use std::collections::BTreeSet;

use crate::documents::DocumentId;
use crate::project::Project;
use crate::project_call_graph::ProjectCallGraph;
use crate::typed_expressions::typed_project_expressions::TypedProjectExpressions;

pub struct CallGraphAndTypedExpressions<'project> {
    call_graph: ProjectCallGraph<'project>,
    expressions: TypedProjectExpressions<'project>,
}

impl<'project> CallGraphAndTypedExpressions<'project> {
    pub fn new(project: &'project Project) -> Self {
        Self {
            call_graph: ProjectCallGraph::new(project),
            expressions: TypedProjectExpressions::new(project),
        }
    }

    /// The call graph and the expressions of a project in which each of these workflows is invoked
    /// as it is when its file is checked alone.
    pub fn with_workflows_checked_alone(
        project: &'project Project,
        workflows_checked_alone: BTreeSet<DocumentId>,
    ) -> Self {
        Self {
            call_graph: ProjectCallGraph::with_workflows_checked_alone(
                project,
                workflows_checked_alone,
            ),
            expressions: TypedProjectExpressions::new(project),
        }
    }

    pub fn call_graph(&self) -> &ProjectCallGraph<'project> {
        &self.call_graph
    }

    pub fn expressions(&self) -> &TypedProjectExpressions<'project> {
        &self.expressions
    }
}
