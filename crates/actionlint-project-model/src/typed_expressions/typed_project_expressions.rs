use std::cell::OnceCell;
use std::collections::HashMap;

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
    /// The first occurrence of each expression, by the address of the expression.
    first_occurrences: OnceCell<HashMap<*const EmbeddedExpression, usize>>,
}

impl<'project> TypedProjectExpressions<'project> {
    pub fn new(project: &'project Project) -> Self {
        Self {
            project,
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
        self.collected
            .get_or_init(|| collect_expressions(self.project, &step_sites_of(self.project)))
    }
}
