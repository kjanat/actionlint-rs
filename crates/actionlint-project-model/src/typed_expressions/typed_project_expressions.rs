use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::ReusableWorkflowCallJob;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

use crate::matrices_of_jobs::MatricesOfJobs;
use crate::project::Project;
use crate::step_sites::step_sites_of;
use crate::typed_expressions::expression_occurrences::CollectedExpressions;
use crate::typed_expressions::expression_occurrences::ConditionOccurrence;
use crate::typed_expressions::expression_occurrences::ExpressionMeaning;
use crate::typed_expressions::expression_occurrences::ExpressionOccurrence;
use crate::typed_expressions::expression_occurrences::collect_expressions;

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionInputValue<'project> {
    pub name: &'project Spanned<String>,
    pub expression: &'project EmbeddedExpression,
    pub value_type: ValueType,
}

pub struct TypedProjectExpressions<'project> {
    project: &'project Project,
    matrices_of_jobs: Rc<MatricesOfJobs<'project>>,
    collected: OnceCell<CollectedExpressions<'project>>,
    /// The first occurrence of each expression, by the address of the expression.
    first_occurrences: OnceCell<HashMap<*const EmbeddedExpression, usize>>,
}

impl<'project> TypedProjectExpressions<'project> {
    pub fn new(project: &'project Project) -> Self {
        Self::sharing_the_matrices(project, Rc::default())
    }

    pub(crate) fn sharing_the_matrices(
        project: &'project Project,
        matrices_of_jobs: Rc<MatricesOfJobs<'project>>,
    ) -> Self {
        Self {
            project,
            matrices_of_jobs,
            collected: OnceCell::new(),
            first_occurrences: OnceCell::new(),
        }
    }

    pub fn expression_occurrences(&self) -> &[ExpressionOccurrence<'project>] {
        &self.collected().expressions
    }

    pub fn condition_occurrences(&self) -> &[ConditionOccurrence<'project>] {
        &self.collected().conditions
    }

    pub fn expression_input_values_of_call(
        &self,
        call: &'project ReusableWorkflowCallJob,
    ) -> Vec<ExpressionInputValue<'project>> {
        let entries = call.inputs.iter().flat_map(|inputs| &inputs.entries);
        entries
            .filter_map(|entry| {
                let TemplatedMappingEntry::Named {
                    name,
                    value: Templated::SingleExpression(expression),
                } = entry
                else {
                    return None;
                };
                let expression: &'project EmbeddedExpression = expression;
                let occurrence = self.first_occurrence_of(expression)?;
                let ExpressionMeaning::Analyzed(analysis) = &occurrence.meaning else {
                    return None;
                };
                analysis.problems.is_empty().then(|| ExpressionInputValue {
                    name,
                    expression,
                    value_type: analysis.value_type.clone(),
                })
            })
            .collect()
    }

    fn first_occurrence_of(
        &self,
        expression: &'project EmbeddedExpression,
    ) -> Option<&ExpressionOccurrence<'project>> {
        let first_occurrences = self.first_occurrences.get_or_init(|| {
            let mut positions = HashMap::new();
            for (position, occurrence) in self.expression_occurrences().iter().enumerate() {
                positions
                    .entry(std::ptr::from_ref(occurrence.expression))
                    .or_insert(position);
            }
            positions
        });
        self.expression_occurrences()
            .get(*first_occurrences.get(&std::ptr::from_ref(expression))?)
    }

    fn collected(&self) -> &CollectedExpressions<'project> {
        self.collected.get_or_init(|| {
            collect_expressions(
                self.project,
                &step_sites_of(self.project),
                &self.matrices_of_jobs,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use actionlint_workflow_documents::model::DocumentKind;
    use actionlint_workflow_documents::model::JobKind;

    use super::*;
    use crate::DocumentRole;
    use crate::ProjectBuilder;

    fn names_of_typed_inputs<'project>(
        expressions: &TypedProjectExpressions<'project>,
        call: &'project ReusableWorkflowCallJob,
    ) -> Vec<&'project str> {
        expressions
            .expression_input_values_of_call(call)
            .into_iter()
            .map(|input| input.name.value.as_str())
            .collect()
    }

    #[test]
    fn the_inputs_of_calls_share_one_index_of_the_expressions() {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "ci.yml",
                include_str!("fixtures/call-with-two-expression-inputs-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let project = builder.build();
        let call = match &project.documents()[0].job_named("call").unwrap().kind {
            JobKind::ReusableWorkflowCall(call) => call,
            JobKind::StepRunning(_) => panic!("no call"),
        };
        let expressions = TypedProjectExpressions::new(&project);
        let with_an_empty_index = TypedProjectExpressions {
            first_occurrences: OnceCell::from(HashMap::new()),
            ..TypedProjectExpressions::new(&project)
        };
        similar_asserts::assert_eq!(
            actual: [&expressions, &with_an_empty_index]
                .map(|expressions| names_of_typed_inputs(expressions, call)),
            expected: [vec!["branch", "commit"], vec![]]
        );
        similar_asserts::assert_eq!(
            actual: expressions.first_occurrences.get().map(HashMap::len),
            expected: Some(2)
        );
    }
}
