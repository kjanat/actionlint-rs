use actionlint_expression_syntax::{Expression, ExpressionKind};
use actionlint_workflow_model::{Condition, Templated};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StaticCondition {
    Absent,
    ConstantTrue,
    ConstantFalse,
    DependsOnRuntime,
}

pub fn static_condition(condition: Option<&Condition>) -> StaticCondition {
    match condition {
        None | Some(Condition::Empty { .. }) => StaticCondition::Absent,
        Some(Condition::Implicit(expression)) => constant_of(&expression.expression),
        Some(Condition::Templated(Templated::SingleExpression(expression))) => {
            constant_of(&expression.expression)
        }
        Some(Condition::Templated(Templated::Literal(text))) => {
            match text.value.trim().to_ascii_lowercase().as_str() {
                "true" => StaticCondition::ConstantTrue,
                "false" => StaticCondition::ConstantFalse,
                _ => StaticCondition::DependsOnRuntime,
            }
        }
        Some(Condition::Templated(Templated::Interpolated(_))) => StaticCondition::DependsOnRuntime,
    }
}

fn constant_of(expression: &Expression) -> StaticCondition {
    match &expression.kind {
        ExpressionKind::BooleanLiteral(true) => StaticCondition::ConstantTrue,
        ExpressionKind::BooleanLiteral(false) => StaticCondition::ConstantFalse,
        ExpressionKind::Grouping { inner } => constant_of(inner),
        ExpressionKind::NullLiteral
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
    }
}
