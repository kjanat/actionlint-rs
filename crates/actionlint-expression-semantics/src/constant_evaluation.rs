use actionlint_expression_syntax::{
    ComparisonOperator, Expression, ExpressionKind, LogicalOperator,
};
use actionlint_github_runner_compatibility::{
    ComparisonOperator as RunnerComparisonOperator, ConditionComparison, LooseJsonValue,
    compare_condition_values, is_truthy,
};

#[derive(Debug, Clone, PartialEq)]
pub enum ConstantValue {
    Known(LooseJsonValue),
    DependsOnRuntime,
}

pub fn evaluate_constant(expression: &Expression) -> ConstantValue {
    match &expression.kind {
        ExpressionKind::NullLiteral => ConstantValue::Known(LooseJsonValue::Null),
        ExpressionKind::BooleanLiteral(value) => {
            ConstantValue::Known(LooseJsonValue::Boolean(*value))
        }
        ExpressionKind::IntegerLiteral(value) => {
            ConstantValue::Known(LooseJsonValue::Number(f64::from(*value)))
        }
        ExpressionKind::FloatLiteral(value) => ConstantValue::Known(LooseJsonValue::Number(*value)),
        ExpressionKind::StringLiteral(value) => {
            ConstantValue::Known(LooseJsonValue::String(value.clone()))
        }
        ExpressionKind::Grouping { inner } => evaluate_constant(inner),
        ExpressionKind::LogicalNot { operand } => match evaluate_constant(operand) {
            ConstantValue::Known(value) => {
                ConstantValue::Known(LooseJsonValue::Boolean(!is_truthy(&value)))
            }
            ConstantValue::DependsOnRuntime => ConstantValue::DependsOnRuntime,
        },
        ExpressionKind::Comparison {
            operator,
            left,
            right,
        } => {
            let (ConstantValue::Known(left), ConstantValue::Known(right)) =
                (evaluate_constant(left), evaluate_constant(right))
            else {
                return ConstantValue::DependsOnRuntime;
            };
            match compare_condition_values(runner_operator(*operator), &left, &right) {
                ConditionComparison::Decided(result) => {
                    ConstantValue::Known(LooseJsonValue::Boolean(result))
                }
                ConditionComparison::IdentityTrackingRequired => ConstantValue::DependsOnRuntime,
            }
        }
        ExpressionKind::LogicalChain { operator, operands } => {
            evaluate_logical_chain(*operator, operands)
        }
        ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::MissingAfterSyntaxError => ConstantValue::DependsOnRuntime,
    }
}

// And and Or return the deciding operand at upstream/actions-runner src/Sdk/Expressions/Sdk/Operators/And.cs:41.
fn evaluate_logical_chain(operator: LogicalOperator, operands: &[Expression]) -> ConstantValue {
    let mut last = ConstantValue::DependsOnRuntime;
    for operand in operands {
        let ConstantValue::Known(value) = evaluate_constant(operand) else {
            return ConstantValue::DependsOnRuntime;
        };
        let decides = match operator {
            LogicalOperator::And => !is_truthy(&value),
            LogicalOperator::Or => is_truthy(&value),
        };
        if decides {
            return ConstantValue::Known(value);
        }
        last = ConstantValue::Known(value);
    }
    last
}

fn runner_operator(operator: ComparisonOperator) -> RunnerComparisonOperator {
    match operator {
        ComparisonOperator::Less => RunnerComparisonOperator::Less,
        ComparisonOperator::LessOrEqual => RunnerComparisonOperator::LessOrEqual,
        ComparisonOperator::Greater => RunnerComparisonOperator::Greater,
        ComparisonOperator::GreaterOrEqual => RunnerComparisonOperator::GreaterOrEqual,
        ComparisonOperator::Equal => RunnerComparisonOperator::Equal,
        ComparisonOperator::NotEqual => RunnerComparisonOperator::NotEqual,
    }
}
