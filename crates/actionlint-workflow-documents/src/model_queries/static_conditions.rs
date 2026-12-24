use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::constant_evaluation::{
    ConstantValue, evaluate_constant,
};
use actionlint_github_actions_expressions::runner_values::is_truthy;
use actionlint_github_actions_expressions::syntax::{Expression, ExpressionKind, parse_expression};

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

/// A constant condition reads as true or false like any value, and `success()` gates the step
/// as an absent condition does.
fn constant_of(expression: &Expression) -> StaticCondition {
    match evaluate_constant(expression) {
        ConstantValue::Known(value) if is_truthy(&value) => StaticCondition::ConstantTrue,
        ConstantValue::Known(_) => StaticCondition::ConstantFalse,
        ConstantValue::DependsOnRuntime => match &expression.kind {
            ExpressionKind::Grouping { inner } => constant_of(inner),
            ExpressionKind::FunctionCall {
                function,
                arguments,
            } if arguments.is_empty()
                && BuiltinFunction::from_spelling(&function.spelling)
                    == Some(BuiltinFunction::Success) =>
            {
                StaticCondition::ConstantTrue
            }
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::StringLiteral(_)
            | ExpressionKind::ContextAccess(_)
            | ExpressionKind::PropertyDereference { .. }
            | ExpressionKind::IndexAccess { .. }
            | ExpressionKind::ObjectFilter { .. }
            | ExpressionKind::FunctionCall { .. }
            | ExpressionKind::LogicalNot { .. }
            | ExpressionKind::Comparison { .. }
            | ExpressionKind::LogicalChain { .. }
            | ExpressionKind::MissingAfterSyntaxError => StaticCondition::DependsOnRuntime,
        },
    }
}
