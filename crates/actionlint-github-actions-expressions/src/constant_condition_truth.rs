use crate::builtin_functions::BuiltinFunction;
use crate::constant_evaluation::ConstantValue;
use crate::constant_evaluation::evaluate_constant;
use crate::runner_values::is_truthy;
use crate::syntax::Expression;
use crate::syntax::ExpressionKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionTruth {
    AlwaysTrue,
    AlwaysFalse,
    DecidedAtRuntime,
}

/// The truth of the value of an expression, also as an operand or an argument of a larger one. A
/// constant value reads as true or false. The runtime decides every other value, that of
/// `success()` included.
pub fn constant_condition_truth(expression: &Expression) -> ConditionTruth {
    match evaluate_constant(expression) {
        ConstantValue::Known(value) if is_truthy(&value) => ConditionTruth::AlwaysTrue,
        ConstantValue::Known(_) => ConditionTruth::AlwaysFalse,
        ConstantValue::DependsOnRuntime => ConditionTruth::DecidedAtRuntime,
    }
}

/// Whether an expression that is the whole `if` lets a step or job run wherever one without `if`
/// runs.
///
/// GitHub ran or skipped a step or job under `success()` together with one without `if` in ten
/// settings, among them runs 51732406228, 51732406065 and 51735184820. `always()` ran after a
/// failed step, a failed need and a failed composite step: runs 51732406406, 51735185269 and
/// 51735184820.
pub fn constant_truth_of_a_whole_condition(expression: &Expression) -> ConditionTruth {
    match constant_condition_truth(expression) {
        ConditionTruth::AlwaysTrue => ConditionTruth::AlwaysTrue,
        ConditionTruth::AlwaysFalse => ConditionTruth::AlwaysFalse,
        ConditionTruth::DecidedAtRuntime => match &expression.kind {
            ExpressionKind::Grouping { inner } => constant_truth_of_a_whole_condition(inner),
            ExpressionKind::FunctionCall {
                function,
                arguments,
            } if arguments.is_empty()
                && matches!(
                    BuiltinFunction::from_spelling(&function.spelling),
                    Some(BuiltinFunction::Success | BuiltinFunction::Always)
                ) =>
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
