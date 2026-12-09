use actionlint_source_text::{ByteOffset, Span};

use crate::parser::parse_expression;
use crate::syntax_tree::{Expression, ExpressionKind, Identifier, LogicalOperator};

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

#[test]
fn preorder_walk_finds_every_context_access_and_function_call() {
    let parsed = parse_expression(
        "contains(github.event.labels.*.name, inputs[env.KEY]) && !failure() || (vars.X == fromJSON('1'))",
    );
    assert_eq!(parsed.errors, []);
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
    assert_eq!(contexts, ["github", "inputs", "env", "vars"]);
    assert_eq!(functions, ["contains", "failure", "fromJSON"]);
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
    assert_eq!(names, [span(0, 4), span(8, 9)]);
    assert_eq!(parse_expression("'leaf'").expression.children().len(), 0);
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
        assert_eq!(
            parse_expression(text).expression.leading_token_span(),
            expected,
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
    assert_eq!(empty_chain.leading_token_span(), span(3, 9));
}

#[test]
fn identifiers_compare_case_insensitively_through_their_lowercase_name() {
    let identifier = Identifier {
        spelling: "fromJSON".to_owned(),
        span: span(0, 8),
    };
    assert_eq!(identifier.case_insensitive_name(), "fromjson");
}
