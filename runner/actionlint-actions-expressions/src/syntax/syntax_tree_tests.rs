use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;

use crate::syntax::parser::parse_expression;
use crate::syntax::syntax_tree::Expression;
use crate::syntax::syntax_tree::ExpressionKind;
use crate::syntax::syntax_tree::Identifier;
use crate::syntax::syntax_tree::LogicalOperator;

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

#[test]
fn preorder_walk_finds_every_context_access_and_function_call() {
    let parsed = parse_expression(
        "contains(github.event.labels.*.name, inputs[env.KEY]) && !failure() || (vars.X == fromJSON('1'))",
    );
    similar_asserts::assert_eq!(actual: parsed.errors, expected: []);
    let mut contexts = Vec::new();
    let mut functions = Vec::new();
    for expression in parsed.expression.self_and_descendants_in_preorder() {
        match &expression.kind {
            ExpressionKind::ContextAccess(name) => contexts.push(name.spelling.as_str()),
            ExpressionKind::FunctionCall { function, .. } => {
                functions.push(function.spelling.as_str())
            }
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::StringLiteral(_)
            | ExpressionKind::PropertyDereference { .. }
            | ExpressionKind::IndexAccess { .. }
            | ExpressionKind::ObjectFilter { .. }
            | ExpressionKind::LogicalNot { .. }
            | ExpressionKind::Comparison { .. }
            | ExpressionKind::LogicalChain { .. }
            | ExpressionKind::Grouping { .. }
            | ExpressionKind::MissingAfterSyntaxError => {}
        }
    }
    similar_asserts::assert_eq!(actual: contexts, expected: ["github", "inputs", "env", "vars"]);
    similar_asserts::assert_eq!(actual: functions, expected: ["contains", "failure", "fromJSON"]);
}

#[test]
fn children_are_listed_in_source_order() {
    let parsed = parse_expression("a[b] == c");
    let names: Vec<_> = parsed
        .expression
        .children()
        .into_iter()
        .map(|child| child.span)
        .collect();
    similar_asserts::assert_eq!(actual: names, expected: [span(0, 4), span(8, 9)]);
    similar_asserts::assert_eq!(actual: parse_expression("'leaf'").expression.children().len(), expected: 0);
}

#[test]
fn enclosing_parentheses_are_stripped_down_to_the_first_expression_that_is_no_group() {
    for (text, expected) in [
        ("a", span(0, 1)),
        ("(a)", span(1, 2)),
        ("((a.b))", span(2, 5)),
        ("(a) == b", span(0, 8)),
        ("((a) == b)", span(1, 9)),
    ] {
        similar_asserts::assert_eq!(
            actual: parse_expression(text)
                .expression
                .without_enclosing_parentheses()
                .span,
            expected: expected,
            "{text}"
        );
    }
}

#[test]
fn leading_token_span_follows_go_first_token_rules() {
    for (text, expected) in [
        ("(a).b", span(1, 2)),
        ("a.*", span(0, 1)),
        ("x[0]", span(0, 1)),
        ("1 < 2", span(0, 1)),
        ("a || b", span(0, 1)),
        ("format('{0}', 1)", span(0, 6)),
        ("!x", span(0, 1)),
        ("'text'", span(0, 6)),
    ] {
        similar_asserts::assert_eq!(
            actual: parse_expression(text).expression.leading_token_span(),
            expected: expected,
            "{text}"
        );
    }
    let empty_chain = Expression {
        span: span(3, 9),
        kind: ExpressionKind::LogicalChain {
            operator: LogicalOperator::And,
            operands: Vec::new(),
        },
    };
    similar_asserts::assert_eq!(actual: empty_chain.leading_token_span(), expected: span(3, 9));
}

#[test]
fn identifiers_compare_case_insensitively_through_their_lowercase_name() {
    let identifier = Identifier {
        spelling: "fromJSON".to_owned(),
        span: span(0, 8),
    };
    similar_asserts::assert_eq!(actual: identifier.case_insensitive_name(), expected: "fromjson");
}
