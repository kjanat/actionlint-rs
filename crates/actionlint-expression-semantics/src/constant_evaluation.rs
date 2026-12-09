use actionlint_expression_syntax::{
    ComparisonOperator, Expression, ExpressionKind, LogicalOperator,
};
use actionlint_github_runner_compatibility::{
    ComparisonOperator as RunnerComparisonOperator, ConditionComparison, LooseJsonValue,
    StringConversion, compare_condition_values, convert_to_function_string, convert_to_join_string,
    convert_to_predicate_string, is_truthy, ordinal_ignore_case_key, read_loose_json,
};

use crate::builtin_functions::BuiltinFunction;
use crate::format_strings::render_format_string;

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
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => match BuiltinFunction::from_spelling(&function.spelling) {
            Some(builtin) => evaluate_function(builtin, arguments),
            None => ConstantValue::DependsOnRuntime,
        },
        ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::MissingAfterSyntaxError => ConstantValue::DependsOnRuntime,
    }
}

fn known_arguments(arguments: &[Expression]) -> Option<Vec<LooseJsonValue>> {
    arguments
        .iter()
        .map(|argument| match evaluate_constant(argument) {
            ConstantValue::Known(value) => Some(value),
            ConstantValue::DependsOnRuntime => None,
        })
        .collect()
}

fn determined(conversion: StringConversion) -> Option<String> {
    match conversion {
        StringConversion::Determined(text) => Some(text),
        StringConversion::Undetermined => None,
    }
}

/// The folds follow the runner functions.
///
/// - [`DTExpressions2` `Functions` directory][functions]
///
/// [functions]: https://github.com/actions/runner/tree/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions
fn evaluate_function(builtin: BuiltinFunction, arguments: &[Expression]) -> ConstantValue {
    let folded = match builtin {
        BuiltinFunction::FromJson => match arguments {
            [argument] => return evaluate_json_reading(argument),
            _ => None,
        },
        BuiltinFunction::Join => fold_join(arguments),
        BuiltinFunction::Contains => {
            known_arguments(arguments).and_then(|values| fold_contains(&values))
        }
        BuiltinFunction::StartsWith | BuiltinFunction::EndsWith => {
            known_arguments(arguments).and_then(|values| fold_affix_test(builtin, &values))
        }
        BuiltinFunction::Format => {
            known_arguments(arguments).and_then(|values| fold_format(&values))
        }
        BuiltinFunction::Case
        | BuiltinFunction::ToJson
        | BuiltinFunction::HashFiles
        | BuiltinFunction::Success
        | BuiltinFunction::Always
        | BuiltinFunction::Cancelled
        | BuiltinFunction::Failure => None,
    };
    folded.map_or(ConstantValue::DependsOnRuntime, ConstantValue::Known)
}

fn fold_join(arguments: &[Expression]) -> Option<LooseJsonValue> {
    let (items, separator) = match arguments {
        [items] => (items, None),
        [items, separator] => (items, Some(separator)),
        _ => return None,
    };
    let ConstantValue::Known(items) = evaluate_constant(items) else {
        return None;
    };
    let text = match items {
        LooseJsonValue::Array(elements) if elements.len() > 1 => {
            let separator = match separator.map(evaluate_constant) {
                None => ",".to_owned(),
                Some(ConstantValue::Known(value)) if value.is_composite() => ",".to_owned(),
                Some(ConstantValue::Known(value)) => {
                    determined(convert_to_predicate_string(&value))?
                }
                Some(ConstantValue::DependsOnRuntime) => return None,
            };
            elements
                .iter()
                .map(|element| determined(convert_to_join_string(element)))
                .collect::<Option<Vec<_>>>()?
                .join(&separator)
        }
        LooseJsonValue::Array(elements) => match elements.first() {
            Some(element) => determined(convert_to_join_string(element))?,
            None => String::new(),
        },
        LooseJsonValue::Object(_) => String::new(),
        primitive @ LooseJsonValue::Null
        | primitive @ LooseJsonValue::Boolean(_)
        | primitive @ LooseJsonValue::Number(_)
        | primitive @ LooseJsonValue::String(_) => {
            determined(convert_to_predicate_string(&primitive))?
        }
    };
    Some(LooseJsonValue::String(text))
}

fn fold_contains(values: &[LooseJsonValue]) -> Option<LooseJsonValue> {
    let [left, right] = values else {
        return None;
    };
    let found = match left {
        LooseJsonValue::Array(items) => {
            let mut found = false;
            for item in items {
                match compare_condition_values(RunnerComparisonOperator::Equal, right, item) {
                    ConditionComparison::Decided(equal) => found = found || equal,
                    ConditionComparison::IdentityTrackingRequired => return None,
                }
            }
            found
        }
        LooseJsonValue::Object(_) => false,
        _ if right.is_composite() => false,
        primitive @ LooseJsonValue::Null
        | primitive @ LooseJsonValue::Boolean(_)
        | primitive @ LooseJsonValue::Number(_)
        | primitive @ LooseJsonValue::String(_) => {
            let haystack =
                ordinal_ignore_case_key(&determined(convert_to_predicate_string(primitive))?);
            let needle = ordinal_ignore_case_key(&determined(convert_to_predicate_string(right))?);
            haystack.contains(&needle)
        }
    };
    Some(LooseJsonValue::Boolean(found))
}

fn fold_affix_test(builtin: BuiltinFunction, values: &[LooseJsonValue]) -> Option<LooseJsonValue> {
    let [left, right] = values else {
        return None;
    };
    if left.is_composite() || right.is_composite() {
        return Some(LooseJsonValue::Boolean(false));
    }
    let text = ordinal_ignore_case_key(&determined(convert_to_predicate_string(left))?);
    let affix = ordinal_ignore_case_key(&determined(convert_to_predicate_string(right))?);
    let matched = if builtin == BuiltinFunction::StartsWith {
        text.starts_with(&affix)
    } else {
        text.ends_with(&affix)
    };
    Some(LooseJsonValue::Boolean(matched))
}

fn fold_format(values: &[LooseJsonValue]) -> Option<LooseJsonValue> {
    let (format, arguments) = values.split_first()?;
    let format = determined(convert_to_function_string(format))?;
    let arguments = arguments
        .iter()
        .map(|argument| determined(convert_to_function_string(argument)))
        .collect::<Option<Vec<_>>>()?;
    render_format_string(&format, &arguments).map(LooseJsonValue::String)
}

fn evaluate_json_reading(argument: &Expression) -> ConstantValue {
    match evaluate_constant(argument) {
        ConstantValue::Known(LooseJsonValue::String(text)) => match read_loose_json(&text) {
            Ok(reading) => ConstantValue::Known(reading.value),
            Err(_) => ConstantValue::DependsOnRuntime,
        },
        ConstantValue::Known(_) | ConstantValue::DependsOnRuntime => {
            ConstantValue::DependsOnRuntime
        }
    }
}

/// `&&` and `||` return the deciding operand.
///
/// - `&&`: [`And.cs`, line 41][and]
/// - `||`: [`Or.cs`, line 41][or]
///
/// [and]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/And.cs#L41
/// [or]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Or.cs#L41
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
