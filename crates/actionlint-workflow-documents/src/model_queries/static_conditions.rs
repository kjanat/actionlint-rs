use actionlint_github_actions_expressions::constant_condition_truth::{
    ConditionTruth, constant_condition_truth_with_success_as_true,
};
use actionlint_github_actions_expressions::syntax::{Expression, parse_expression};

use crate::model::{Condition, Templated};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StaticCondition {
    Absent,
    ConstantTrue,
    ConstantFalse,
    DependsOnRuntime,
}

/// A condition written as one string literal, such as `${{ 'success()' }}`, holds the text of the
/// condition, and an empty text is an absent condition.
pub fn static_condition(condition: Option<&Condition>) -> StaticCondition {
    match condition {
        None | Some(Condition::Empty { .. }) => StaticCondition::Absent,
        Some(Condition::Implicit(expression)) => constant_of(&expression.expression),
        Some(Condition::Templated(Templated::SingleExpression(expression))) => {
            constant_of(&expression.expression)
        }
        Some(Condition::Templated(Templated::Literal(text))) if text.value.trim().is_empty() => {
            StaticCondition::Absent
        }
        Some(Condition::Templated(Templated::Literal(text))) => {
            let parsed = parse_expression(&text.value);
            if parsed.errors.is_empty() {
                constant_of(&parsed.expression)
            } else {
                StaticCondition::DependsOnRuntime
            }
        }
        Some(Condition::Templated(Templated::Interpolated(_))) => StaticCondition::DependsOnRuntime,
    }
}

fn constant_of(expression: &Expression) -> StaticCondition {
    match constant_condition_truth_with_success_as_true(expression) {
        ConditionTruth::AlwaysTrue => StaticCondition::ConstantTrue,
        ConditionTruth::AlwaysFalse => StaticCondition::ConstantFalse,
        ConditionTruth::DecidedAtRuntime => StaticCondition::DependsOnRuntime,
    }
}
