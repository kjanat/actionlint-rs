use crate::builtin_functions::BuiltinFunction;
use crate::constant_evaluation::{ConstantValue, evaluate_constant};
use crate::runner_values::is_truthy;
use crate::syntax::{Expression, ExpressionKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionTruth {
    AlwaysTrue,
    AlwaysFalse,
    DecidedAtRuntime,
}

/// A constant condition reads as true or false like any value. The runtime decides every other
/// condition, `success()` included.
pub fn constant_condition_truth(expression: &Expression) -> ConditionTruth {
    match evaluate_constant(expression) {
        ConstantValue::Known(value) if is_truthy(&value) => ConditionTruth::AlwaysTrue,
        ConstantValue::Known(_) => ConditionTruth::AlwaysFalse,
        ConstantValue::DependsOnRuntime => ConditionTruth::DecidedAtRuntime,
    }
}

/// A constant condition reads as true or false like any value, and `success()` gates the step
/// as an absent condition does.
pub fn constant_condition_truth_with_success_as_true(expression: &Expression) -> ConditionTruth {
    match constant_condition_truth(expression) {
        ConditionTruth::AlwaysTrue => ConditionTruth::AlwaysTrue,
        ConditionTruth::AlwaysFalse => ConditionTruth::AlwaysFalse,
        ConditionTruth::DecidedAtRuntime => match &expression.kind {
            ExpressionKind::Grouping { inner } => {
                constant_condition_truth_with_success_as_true(inner)
            }
            ExpressionKind::FunctionCall {
                function,
                arguments,
            } if arguments.is_empty()
                && BuiltinFunction::from_spelling(&function.spelling)
                    == Some(BuiltinFunction::Success) =>
            {
                ConditionTruth::AlwaysTrue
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
            | ExpressionKind::MissingAfterSyntaxError => ConditionTruth::DecidedAtRuntime,
        },
    }
}
