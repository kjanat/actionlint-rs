use crate::runner_values::RunnerExpressionValue;
use crate::syntax::Expression;
use crate::syntax::ExpressionKind;

/// The lower-case names of a reference such as `github.event_name` or `github['event_name']`.
pub fn reference_path(expression: &Expression) -> Option<Vec<String>> {
    match &expression.kind {
        ExpressionKind::ContextAccess(context) => Some(vec![context.case_insensitive_name()]),
        ExpressionKind::PropertyDereference { receiver, property } => {
            let mut path = reference_path(receiver)?;
            path.push(property.case_insensitive_name());
            Some(path)
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let ExpressionKind::StringLiteral(name) = &index.without_enclosing_parentheses().kind
            else {
                return None;
            };
            let mut path = reference_path(operand)?;
            path.push(name.to_ascii_lowercase());
            Some(path)
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn literal_of(value: RunnerExpressionValue) -> Option<ExpressionKind> {
    match value {
        RunnerExpressionValue::Null => Some(ExpressionKind::NullLiteral),
        RunnerExpressionValue::Boolean(value) => Some(ExpressionKind::BooleanLiteral(value)),
        RunnerExpressionValue::Number(value) => Some(ExpressionKind::FloatLiteral(value)),
        RunnerExpressionValue::String(value) => Some(ExpressionKind::StringLiteral(value)),
        RunnerExpressionValue::Array(_) | RunnerExpressionValue::Object(_) => None,
    }
}

/// The expression with a literal in the place of each reference whose value `lookup` knows.
pub fn substituted(
    expression: &Expression,
    lookup: &dyn Fn(&[&str]) -> Option<RunnerExpressionValue>,
) -> Expression {
    if let Some(path) = reference_path(expression) {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        if let Some(kind) = lookup(&path).and_then(literal_of) {
            return Expression {
                span: expression.span,
                kind,
            };
        }
    }
    let boxed = |inner: &Expression| Box::new(substituted(inner, lookup));
    let kind = match &expression.kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            ExpressionKind::PropertyDereference {
                receiver: boxed(receiver),
                property: property.clone(),
            }
        }
        ExpressionKind::IndexAccess { operand, index } => ExpressionKind::IndexAccess {
            operand: boxed(operand),
            index: boxed(index),
        },
        ExpressionKind::ObjectFilter { receiver } => ExpressionKind::ObjectFilter {
            receiver: boxed(receiver),
        },
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => ExpressionKind::FunctionCall {
            function: function.clone(),
            arguments: arguments
                .iter()
                .map(|argument| substituted(argument, lookup))
                .collect(),
        },
        ExpressionKind::LogicalNot { operand } => ExpressionKind::LogicalNot {
            operand: boxed(operand),
        },
        ExpressionKind::Comparison {
            operator,
            left,
            right,
        } => ExpressionKind::Comparison {
            operator: *operator,
            left: boxed(left),
            right: boxed(right),
        },
        ExpressionKind::LogicalChain { operator, operands } => ExpressionKind::LogicalChain {
            operator: *operator,
            operands: operands
                .iter()
                .map(|operand| substituted(operand, lookup))
                .collect(),
        },
        ExpressionKind::Grouping { inner } => ExpressionKind::Grouping {
            inner: boxed(inner),
        },
        kind @ (ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::MissingAfterSyntaxError) => kind.clone(),
    };
    Expression {
        span: expression.span,
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constant_evaluation::ConstantValue;
    use crate::constant_evaluation::evaluate_constant;
    use crate::syntax::parse_expression;

    #[test]
    fn a_known_reference_takes_part_in_the_evaluation_with_its_type() {
        let truth = |text: &str| {
            let parsed = parse_expression(text);
            evaluate_constant(&substituted(&parsed.expression, &|path| match path {
                ["inputs", "publish"] => Some(RunnerExpressionValue::Boolean(false)),
                ["inputs", "mode"] => Some(RunnerExpressionValue::String("fast".to_owned())),
                ["inputs", "count"] => Some(RunnerExpressionValue::Number(2.0)),
                [..] => None,
            }))
        };
        let boolean = |value| ConstantValue::Known(RunnerExpressionValue::Boolean(value));
        similar_asserts::assert_eq!(
            actual: [
                truth("inputs.publish"),
                truth("inputs.Mode == 'FAST'"),
                truth("inputs.count > 1"),
                truth("inputs.other == 'x'"),
                truth("inputs['publish']"),
                truth("inputs['Mode'] == 'fast'"),
                truth("inputs[('count')] > 1"),
                truth("inputs[inputs.mode]"),
            ],
            expected: [
                boolean(false),
                boolean(true),
                boolean(true),
                ConstantValue::DependsOnRuntime,
                boolean(false),
                boolean(true),
                boolean(true),
                ConstantValue::DependsOnRuntime,
            ]
        );
    }
}
