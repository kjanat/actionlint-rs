use crate::constant_evaluation::ConstantValue;
use crate::constant_evaluation::evaluate_constant;
use crate::runner_values::RunnerExpressionValue;
use crate::syntax::Expression;
use crate::syntax::ExpressionKind;
use crate::syntax::LogicalOperator;
use crate::syntax::parse_expression;

const MAXIMUM_ALTERNATIVES: usize = 32;
const MAXIMUM_ALTERNATIVE_BYTES: usize = 64 * 1024;
const MAXIMUM_ALTERNATIVE_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
enum Alternative {
    Null,
    Boolean(bool),
    Number(f64),
    Text(String),
    Opaque { truthy: bool },
}

impl Alternative {
    fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Boolean(value) => *value,
            Self::Number(value) => *value != 0.0 && !value.is_nan(),
            Self::Text(value) => !value.is_empty(),
            Self::Opaque { truthy } => *truthy,
        }
    }
}

/// The enumeration follows `StringAlternatives` in the Go implementation, limited to the constant
/// folding that [`evaluate_constant`] implements.
///
/// - [`string_alternatives.go`, line 19][string-alternatives]
///
/// [string-alternatives]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/expressions/evaluate/string_alternatives.go#L19
pub fn template_string_alternatives(inner_expression: &str) -> Option<Vec<String>> {
    let parsed = parse_expression(inner_expression);
    if !parsed.errors.is_empty() {
        return None;
    }
    value_alternatives(&parsed.expression, 0)?
        .into_iter()
        .map(|alternative| match alternative {
            Alternative::Text(text) => Some(text),
            Alternative::Null
            | Alternative::Boolean(_)
            | Alternative::Number(_)
            | Alternative::Opaque { .. } => None,
        })
        .collect()
}

fn value_alternatives(expression: &Expression, depth: usize) -> Option<Vec<Alternative>> {
    if depth > MAXIMUM_ALTERNATIVE_DEPTH {
        return None;
    }
    if let ConstantValue::Known(value) = evaluate_constant(expression) {
        return Some(vec![match value {
            RunnerExpressionValue::Null => Alternative::Null,
            RunnerExpressionValue::Boolean(value) => Alternative::Boolean(value),
            RunnerExpressionValue::Number(value) => Alternative::Number(value),
            RunnerExpressionValue::String(value) if value.len() > MAXIMUM_ALTERNATIVE_BYTES => {
                return None;
            }
            RunnerExpressionValue::String(value) => Alternative::Text(value),
            RunnerExpressionValue::Array(_) | RunnerExpressionValue::Object(_) => {
                Alternative::Opaque { truthy: true }
            }
        }]);
    }
    match &expression.kind {
        ExpressionKind::Grouping { inner } => value_alternatives(inner, depth + 1),
        ExpressionKind::Comparison { .. } | ExpressionKind::LogicalNot { .. } => Some(vec![
            Alternative::Boolean(true),
            Alternative::Boolean(false),
        ]),
        ExpressionKind::LogicalChain { operator, operands } => {
            chain_alternatives(*operator, operands, depth)
        }
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => {
            let name = function.case_insensitive_name();
            if is_boolean_function(&name) {
                Some(vec![
                    Alternative::Boolean(true),
                    Alternative::Boolean(false),
                ])
            } else if name == "case" {
                case_alternatives(arguments, depth)
            } else {
                None
            }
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
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn is_boolean_function(lowercase_name: &str) -> bool {
    matches!(
        lowercase_name,
        "contains" | "startswith" | "endswith" | "success" | "failure" | "cancelled" | "always"
    )
}

fn chain_alternatives(
    operator: LogicalOperator,
    operands: &[Expression],
    depth: usize,
) -> Option<Vec<Alternative>> {
    let (last, earlier) = operands.split_last()?;
    let left = match earlier {
        [] => return value_alternatives(last, depth + 1),
        [single] => value_alternatives(single, depth + 1),
        several => chain_alternatives(operator, several, depth + 1),
    };
    let left = left.unwrap_or_else(|| {
        vec![
            Alternative::Opaque { truthy: true },
            Alternative::Opaque { truthy: false },
        ]
    });
    let returns_left = operator == LogicalOperator::Or;
    let mut results = Vec::new();
    let mut continues = false;
    for value in left {
        if value.is_truthy() == returns_left {
            results = union(results, vec![value])?;
        } else {
            continues = true;
        }
    }
    if !continues {
        return Some(results);
    }
    union(results, value_alternatives(last, depth + 1)?)
}

fn case_alternatives(arguments: &[Expression], depth: usize) -> Option<Vec<Alternative>> {
    if arguments.len() < 3 || arguments.len() % 2 != 1 {
        return None;
    }
    let (fallback, pairs) = arguments.split_last()?;
    let mut results = Vec::new();
    for pair in pairs.chunks(2) {
        let [predicate, branch] = pair else {
            return None;
        };
        let known_predicate = match evaluate_constant(predicate) {
            ConstantValue::Known(RunnerExpressionValue::Boolean(condition)) => Some(condition),
            ConstantValue::Known(_) => return None,
            ConstantValue::DependsOnRuntime => None,
        };
        if known_predicate == Some(false) {
            continue;
        }
        results = union(results, value_alternatives(branch, depth + 1)?)?;
        if known_predicate == Some(true) {
            return Some(results);
        }
    }
    union(results, value_alternatives(fallback, depth + 1)?)
}

fn union(mut first: Vec<Alternative>, second: Vec<Alternative>) -> Option<Vec<Alternative>> {
    for value in second {
        if !first.contains(&value) {
            if first.len() == MAXIMUM_ALTERNATIVES {
                return None;
            }
            first.push(value);
        }
    }
    Some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alternatives(inner: &str) -> Option<Vec<String>> {
        template_string_alternatives(inner)
    }

    fn texts(values: &[&str]) -> Option<Vec<String>> {
        Some(values.iter().map(|value| (*value).to_owned()).collect())
    }

    #[test]
    fn case_expressions_enumerate_their_branches() {
        similar_asserts::assert_eq!(
            actual: alternatives(" case(inputs.autofix == 'true', '--excludes .github', '') "),
            expected: texts(&["--excludes .github", ""])
        );
        similar_asserts::assert_eq!(
            actual: alternatives(" case(true, '--safe', inputs.unknown) "),
            expected: texts(&["--safe"])
        );
        similar_asserts::assert_eq!(
            actual: alternatives(" case(false, inputs.unknown, '--safe') "),
            expected: texts(&["--safe"])
        );
        similar_asserts::assert_eq!(
            actual: alternatives(" case(inputs.enabled, 'a', 'a') "),
            expected: texts(&["a"])
        );
        similar_asserts::assert_eq!(
            actual: alternatives(" case(inputs.a, case(inputs.b, 'a', 'b'), 'c') "),
            expected: texts(&["a", "b", "c"])
        );
        similar_asserts::assert_eq!(
            actual: alternatives(" CASE(inputs.a == 'x', 'p', inputs.a == 'y', 'q', 'r') "),
            expected: texts(&["p", "q", "r"])
        );
    }

    #[test]
    fn case_expressions_with_unknown_outputs_or_invalid_shapes_are_not_enumerable() {
        for inner in [
            " case(inputs.autofix == 'true', inputs.version, '') ",
            " case('true', '--safe', '') ",
            " case(inputs.a, 'a') ",
            " case(inputs.a, 'a', 'b', 'c') ",
            " case(inputs.b == 'c', inputs.a && 'x', 'y') ",
            " case(",
        ] {
            similar_asserts::assert_eq!(actual: alternatives(inner), expected: None, "{inner}");
        }
    }

    #[test]
    fn logical_choices_enumerate_the_reachable_operands() {
        let cases = [
            (
                " inputs.a != 'true' && '--exclude=.[^/]*' || '' ",
                texts(&["--exclude=.[^/]*", ""]),
            ),
            (
                " inputs.a == '1' && 'one' || inputs.a == '2' && 'two' || 'other' ",
                texts(&["one", "two", "other"]),
            ),
            (" inputs.a == 'b' && '' || 'x' ", texts(&["x"])),
            (
                " contains(inputs.a, 'b') && 'x' || 'y' ",
                texts(&["x", "y"]),
            ),
            (
                " startsWith(inputs.a, 'b') && 'x' || 'y' ",
                texts(&["x", "y"]),
            ),
            (
                " endsWith(inputs.a, 'b') && 'x' || 'y' ",
                texts(&["x", "y"]),
            ),
            (" !inputs.a && 'x' || 'y' ", texts(&["x", "y"])),
            (" failure() && 'x' || 'y' ", texts(&["x", "y"])),
            (" success() && 'x' || 'y' ", texts(&["x", "y"])),
            (" cancelled() && 'x' || 'y' ", texts(&["x", "y"])),
            (" always() && 'x' || 'y' ", texts(&["x", "y"])),
            (" inputs.a && 'x' || 'y' ", texts(&["x", "y"])),
            (" inputs.a && '' || 'y' ", texts(&["y"])),
            (" (inputs.a == 'b' && 'x' || 'y') ", texts(&["x", "y"])),
            (" 'literal' ", texts(&["literal"])),
            (" '' ", texts(&[""])),
            (" 'a' == 'a' && 'x' || 'y' ", texts(&["x"])),
            (
                " format('--option {0}', 'value') ",
                texts(&["--option value"]),
            ),
        ];
        for (inner, expected) in cases {
            similar_asserts::assert_eq!(actual: alternatives(inner), expected: expected, "{inner}");
        }
    }

    #[test]
    fn expressions_that_may_yield_non_text_or_unknown_values_are_not_enumerable() {
        for inner in [
            " inputs.a == 'b' && 'x' ",
            " inputs.a == 'b' || 'x' ",
            " inputs.a || 'x' ",
            " inputs.a == 'b' && inputs.c || 'y' ",
            " inputs.a == 'b' && 'x' || inputs.c ",
            " github.sha ",
            " true ",
            " null ",
            " 1 ",
            " 1.5 ",
            " inputs.a == 'b' ",
            " format('--option {0}', inputs.value) ",
            " ",
        ] {
            similar_asserts::assert_eq!(actual: alternatives(inner), expected: None, "{inner}");
        }
    }

    #[test]
    fn the_size_and_count_limits_stop_enumeration() {
        let large = "a".repeat(MAXIMUM_ALTERNATIVE_BYTES + 1);
        similar_asserts::assert_eq!(actual: alternatives(&format!(" '{large}' ")), expected: None);
        let within = "a".repeat(MAXIMUM_ALTERNATIVE_BYTES);
        similar_asserts::assert_eq!(actual: alternatives(&format!(" '{within}' ")), expected: Some(vec![within]));
        let branches: Vec<String> = (0..=MAXIMUM_ALTERNATIVES)
            .map(|index| format!("inputs.a == '{index}', '{index}'"))
            .collect();
        let at_limit = &branches[..MAXIMUM_ALTERNATIVES - 1];
        let case = |branches: &[String], fallback: &str| {
            format!(" case({}, {fallback}) ", branches.join(", "))
        };
        similar_asserts::assert_eq!(
            actual: alternatives(&case(at_limit, "'other'")).map(|values| values.len()),
            expected: Some(MAXIMUM_ALTERNATIVES)
        );
        similar_asserts::assert_eq!(
            actual: alternatives(&case(&branches[..MAXIMUM_ALTERNATIVES], "'other'")),
            expected: None
        );
        let nested = format!(
            "{}inputs.a == 'x' && 'p' || 'q'{}",
            "(".repeat(MAXIMUM_ALTERNATIVE_DEPTH + 2),
            ")".repeat(MAXIMUM_ALTERNATIVE_DEPTH + 2)
        );
        similar_asserts::assert_eq!(actual: alternatives(&nested), expected: None);
        let shallow = format!(
            "{}inputs.a == 'x' && 'p' || 'q'{}",
            "(".repeat(MAXIMUM_ALTERNATIVE_DEPTH - 4),
            ")".repeat(MAXIMUM_ALTERNATIVE_DEPTH - 4)
        );
        similar_asserts::assert_eq!(actual: alternatives(&shallow), expected: texts(&["p", "q"]));
    }
}
