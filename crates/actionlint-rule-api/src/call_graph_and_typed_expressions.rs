use actionlint_project_model::{Project, ProjectCallGraph};
use actionlint_typed_project_expressions::TypedProjectExpressions;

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

    pub fn call_graph(&self) -> &ProjectCallGraph<'project> {
        &self.call_graph
    }

    pub fn expressions(&self) -> &TypedProjectExpressions<'project> {
        &self.expressions
    }
}
