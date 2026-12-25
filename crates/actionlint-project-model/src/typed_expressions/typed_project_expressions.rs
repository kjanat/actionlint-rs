use std::cell::OnceCell;

use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_workflow_documents::model::{
    EmbeddedExpression, ReusableWorkflowCallJob, Spanned, Templated, TemplatedMappingEntry,
};

use crate::project::Project;
use crate::step_sites::step_sites_of;
use crate::typed_expressions::expression_occurrences::{
    CollectedExpressions, ConditionOccurrence, ExpressionMeaning, ExpressionOccurrence,
    collect_expressions,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionInputValue<'project> {
    pub name: &'project Spanned<String>,
    pub expression: &'project EmbeddedExpression,
    pub value_type: ValueType,
}

pub struct TypedProjectExpressions<'project> {
    project: &'project Project,
    collected: OnceCell<CollectedExpressions<'project>>,
}

impl<'project> TypedProjectExpressions<'project> {
    pub fn new(project: &'project Project) -> Self {
        Self {
            project,
            collected: OnceCell::new(),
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
                let occurrence = self
                    .expression_occurrences()
                    .iter()
                    .find(|occurrence| std::ptr::eq(occurrence.expression, expression))?;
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

    fn collected(&self) -> &CollectedExpressions<'project> {
        self.collected
            .get_or_init(|| collect_expressions(self.project, &step_sites_of(self.project)))
    }
}
