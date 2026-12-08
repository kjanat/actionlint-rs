use actionlint_github_runner_compatibility::parse_runner_number;

use crate::parser::{
    ParsedExpression, parse_expression, parse_expression_terminated_by_closing_braces,
    parse_integer_literal,
};
use crate::syntax_errors::SyntaxErrorKind;
use crate::syntax_tree::{ComparisonOperator, Expression, ExpressionKind, LogicalOperator};
use crate::tokens::TokenKind;

const GO_PARSER_TESTS: &str = "internal/languages/expressions/syntax/expr_parser_test.go";
const GO_DEPTH_TESTS: &str =
    "internal/languages/expressions/typecheck/schema_contract_audit_test.go";

pub(crate) fn shape(expression: &Expression) -> String {
    let join =
        |expressions: &[Expression]| expressions.iter().map(shape).collect::<Vec<_>>().join(" ");
    match &expression.kind {
        ExpressionKind::NullLiteral => "null".to_owned(),
        ExpressionKind::BooleanLiteral(value) => value.to_string(),
        ExpressionKind::IntegerLiteral(value) => value.to_string(),
        ExpressionKind::FloatLiteral(value) => format!("{value:?}"),
        ExpressionKind::StringLiteral(value) => format!("'{value}'"),
        ExpressionKind::ContextAccess(name) => name.case_insensitive_name(),
        ExpressionKind::PropertyDereference { receiver, property } => {
            format!(
                "(. {} {})",
                shape(receiver),
                property.case_insensitive_name()
            )
        }
        ExpressionKind::ObjectFilter { receiver } => format!("(.* {})", shape(receiver)),
        ExpressionKind::IndexAccess { operand, index } => {
            format!("([] {} {})", shape(operand), shape(index))
        }
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } if arguments.is_empty() => format!("(call {})", function.spelling),
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => format!("(call {} {})", function.spelling, join(arguments)),
        ExpressionKind::LogicalNot { operand } => format!("(! {})", shape(operand)),
        ExpressionKind::Comparison {
            operator,
            left,
            right,
        } => format!(
            "({} {} {})",
            comparison_symbol(*operator),
            shape(left),
            shape(right)
        ),
        ExpressionKind::LogicalChain { operator, operands } => {
            let symbol = match operator {
                LogicalOperator::And => "&&",
                LogicalOperator::Or => "||",
            };
            format!("({symbol} {})", join(operands))
        }
        ExpressionKind::Grouping { inner } => shape(inner),
        ExpressionKind::MissingAfterSyntaxError => "?".to_owned(),
    }
}

fn comparison_symbol(operator: ComparisonOperator) -> &'static str {
    match operator {
        ComparisonOperator::Less => "<",
        ComparisonOperator::LessOrEqual => "<=",
        ComparisonOperator::Greater => ">",
        ComparisonOperator::GreaterOrEqual => ">=",
        ComparisonOperator::Equal => "==",
        ComparisonOperator::NotEqual => "!=",
    }
}

fn parse_like_go(input: &str) -> ParsedExpression {
    parse_expression_terminated_by_closing_braces(&format!("{input}}}}}"))
}

fn start_and_end(span: actionlint_source_text::Span) -> (usize, usize) {
    (span.start().to_usize(), span.end().to_usize())
}

#[test]
fn go_test_parse_expression_syntax_ok() {
    let cases = [
        ("null literal", "null", "null"),
        ("boolean literal true", "true", "true"),
        ("boolean literal false", "false", "false"),
        ("integer literal", "711", "711"),
        ("negative integer literal", "-10", "-10"),
        ("zero integer literal", "0", "0"),
        ("hex integer literal", "0x1f", "31.0"),
        ("hex integer zero", "0x0", "0.0"),
        ("float literal", "1234.567", "1234.567"),
        ("float literal smaller than 1", "0.567", "0.567"),
        ("float literal zero", "0.0", "0.0"),
        ("negative float literal", "-1234.567", "-1234.567"),
        ("float literal with exponent part", "12e3", "12000.0"),
        (
            "float literal with negative exponent part",
            "-99e-1",
            "-9.9",
        ),
        (
            "float literal with fraction and exponent part",
            "1.2e3",
            "1200.0",
        ),
        (
            "float literal with fraction and negative exponent part",
            "-0.123e-12",
            "-1.23e-13",
        ),
        (
            "float literal with positive exponent part",
            "99e+1",
            "990.0",
        ),
        (
            "float literal with fraction and positive exponent part",
            "0.123e+12",
            "123000000000.0",
        ),
        (
            "float literal with zero-padded exponent part",
            "1e01",
            "10.0",
        ),
        ("float zero value with exponent part", "0e3", "0.0"),
        ("string literal", "'hello, world'", "'hello, world'"),
        ("empty string literal", "''", "''"),
        (
            "string literal with escapes",
            "'''hello''world'''",
            "''hello'world''",
        ),
        (
            "string literal with non-ascii chars",
            "'こんにちは＼(^o^)／世界😊'",
            "'こんにちは＼(^o^)／世界😊'",
        ),
        ("variable", "github", "github"),
        ("variable with uppercase name", "GITHUB", "github"),
        ("func call", "success()", "(call success)"),
        (
            "func call with 1 argument",
            "fromJSON(object)",
            "(call fromJSON object)",
        ),
        (
            "func call with multiple arguments",
            "contains('hello, world', 'o, w')",
            "(call contains 'hello, world' 'o, w')",
        ),
        ("index access", "obj['key']", "([] obj 'key')"),
        ("index access with variable", "obj[a.b]", "([] obj (. a b))"),
        (
            "context expression as index",
            "secrets[matrix.name]",
            "([] secrets (. matrix name))",
        ),
        (
            "function call as index",
            "vars[format('X_{0}', matrix.env)]",
            "([] vars (call format 'X_{0}' (. matrix env)))",
        ),
        (
            "operator precedence inside index",
            "vars[matrix.env == 'DEV' && 'X_DEV' || 'X_PROD']",
            "([] vars (|| (&& (== (. matrix env) 'DEV') 'X_DEV') 'X_PROD'))",
        ),
        (
            "chained dynamic indexes and property",
            "a[b][c].d",
            "(. ([] ([] a b) c) d)",
        ),
        ("< operator", "0 < 1", "(< 0 1)"),
        ("! operator", "!true", "(! true)"),
        ("! operator twice", "!!true", "(! (! true))"),
        ("<= operator", "0 <= 1", "(<= 0 1)"),
        ("> operator", "0 > 1", "(> 0 1)"),
        (">= operator", "0 >= 1", "(>= 0 1)"),
        ("== operator", "0 == 1", "(== 0 1)"),
        ("!= operator", "0 != 1", "(!= 0 1)"),
        ("&& operator", "true && false", "(&& true false)"),
        ("|| operator", "true || false", "(|| true false)"),
        ("nested value", "(42)", "42"),
        (
            "very nested value",
            "((((((((((((((((((42))))))))))))))))))",
            "42",
        ),
        ("object property dereference", "a.b", "(. a b)"),
        (
            "object property dereference with uppercase name",
            "github.EVENT",
            "(. github event)",
        ),
        (
            "nested object property dereference",
            "a.b.c.d",
            "(. (. (. a b) c) d)",
        ),
        (
            "property includes uppercase character",
            "a.doSomething",
            "(. a dosomething)",
        ),
        ("property includes -", "a.foo-bar", "(. a foo-bar)"),
        ("array element dereference", "a.*", "(.* a)"),
        (
            "nested array element dereference",
            "a.*.*.*",
            "(.* (.* (.* a)))",
        ),
        (
            "logical expressions",
            "0 == 0.1 && a < b || x >= !y && true != false",
            "(|| (&& (== 0 0.1) (< a b)) (&& (>= x (! y)) (!= true false)))",
        ),
        (
            "logical expressions with nested expressions",
            "(0 == 0.1) && (a < b || x >= !y) && (true != false)",
            "(&& (== 0 0.1) (|| (< a b) (>= x (! y))) (!= true false))",
        ),
        (
            "logical expressions with more nested expressions",
            "((0 == 0.1) && (a < b || x >= !y)) && (true != false)",
            "(&& (&& (== 0 0.1) (|| (< a b) (>= x (! y)))) (!= true false))",
        ),
        (
            "nested function calls",
            "!contains(some.value, 'foo') && endsWith(join(x.*.y, ', '), 'bar')",
            "(&& (! (call contains (. some value) 'foo')) (call endsWith (call join (. (.* x) y) ', ') 'bar'))",
        ),
        (
            "nested function calls with nested expressions",
            "!((contains((some.value), ('foo'))) && (endsWith((join((x.*.y), (', '))), ('bar'))))",
            "(! (&& (call contains (. some value) 'foo') (call endsWith (call join (. (.* x) y) ', ') 'bar')))",
        ),
        (
            "nested dereferences",
            "contains(github.event['issue'].labels.*.name, 'bug')",
            "(call contains (. (.* (. ([] (. github event) 'issue') labels)) name) 'bug')",
        ),
        (
            "nested dereferences with nested expressions",
            "(((((github.event)['issue']).labels).*).name)",
            "(. (.* (. ([] (. github event) 'issue') labels)) name)",
        ),
    ];
    for (what, input, expected) in cases {
        let parsed = parse_like_go(input);
        assert_eq!(parsed.errors, [], "{GO_PARSER_TESTS}: {what}");
        assert_eq!(
            shape(&parsed.expression),
            expected,
            "{GO_PARSER_TESTS}: {what}"
        );
    }
}

#[test]
fn go_test_parse_expression_syntax_error() {
    use SyntaxErrorKind::*;
    use TokenKind::*;
    let cases = [
        (
            "remaining inputs",
            "42 foo bar",
            TokensAfterExpression {
                remaining: vec![Identifier, Identifier],
            },
            3,
        ),
        (
            "missing operand in || operator",
            "true ||",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            7,
        ),
        (
            "missing operand in && operator",
            "true &&",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            7,
        ),
        (
            "missing operand in < operator",
            "0 <",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            3,
        ),
        (
            "missing operand in <= operator",
            "0 <=",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            4,
        ),
        (
            "missing operand in > operator",
            "0 >",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            3,
        ),
        (
            "missing operand in >= operator",
            "0 >=",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            4,
        ),
        (
            "missing operand in == operator",
            "0 ==",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            4,
        ),
        (
            "missing operand in != operator",
            "0 !=",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            4,
        ),
        (
            "missing operand after ! operator",
            "!",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            1,
        ),
        (
            "missing operand after . operator",
            "foo.",
            UnexpectedTokenAfterDot {
                found: EndOfExpression,
            },
            4,
        ),
        (
            "ident must come after .",
            "foo.42",
            UnexpectedTokenAfterDot {
                found: IntegerLiteral,
            },
            4,
        ),
        (
            "broken index access part1",
            "foo[0",
            UnexpectedTokenInsteadOfClosingBracket {
                found: EndOfExpression,
            },
            5,
        ),
        (
            "broken index access part2",
            "foo[",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            4,
        ),
        (
            "unexpected closing at index access",
            "foo[0)",
            UnexpectedTokenInsteadOfClosingBracket {
                found: RightParenthesis,
            },
            5,
        ),
        (
            "starting with invalid token",
            "[",
            UnexpectedTokenInsteadOfOperand { found: LeftBracket },
            0,
        ),
        (
            "missing closing ) for nested expression",
            "(a",
            UnexpectedTokenInsteadOfClosingParenthesis {
                found: EndOfExpression,
            },
            2,
        ),
        (
            "invalid token at closing nested expression",
            "(a]",
            UnexpectedTokenInsteadOfClosingParenthesis {
                found: RightBracket,
            },
            2,
        ),
        (
            "unexpected end of input while function call part1",
            "foo(",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            4,
        ),
        (
            "unexpected end of input while function call part2",
            "foo(0",
            UnexpectedTokenInFunctionArguments {
                found: EndOfExpression,
            },
            5,
        ),
        (
            "unexpected end of input while function call part3",
            "foo(0,",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            6,
        ),
        (
            "unexpected end of input while function call part4",
            "foo(0, a",
            UnexpectedTokenInFunctionArguments {
                found: EndOfExpression,
            },
            8,
        ),
        (
            "unexpected closing at function call",
            "foo(0]",
            UnexpectedTokenInFunctionArguments {
                found: RightBracket,
            },
            5,
        ),
        (
            "error while parsing nested expression",
            "([",
            UnexpectedTokenInsteadOfOperand { found: LeftBracket },
            1,
        ),
        (
            "empty expression",
            "",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            0,
        ),
        (
            "negative hex integer literal",
            "-0xaf",
            UnrecognizedNumber,
            0,
        ),
    ];
    for (what, input, kind, start) in cases {
        let parsed = parse_like_go(input);
        assert_eq!(parsed.errors.len(), 1, "{GO_PARSER_TESTS}: {what}");
        assert_eq!(parsed.errors[0].kind, kind, "{GO_PARSER_TESTS}: {what}");
        assert_eq!(
            parsed.errors[0].span.start().to_usize(),
            start,
            "{GO_PARSER_TESTS}: {what}"
        );
    }
}

#[test]
fn go_test_parse_expression_number_literals_error() {
    assert_eq!(parse_integer_literal("abc"), None, "{GO_PARSER_TESTS}");
    assert!(parse_runner_number("abc").is_nan(), "{GO_PARSER_TESTS}");
}

#[test]
fn go_test_parse_expression_token_position() {
    let cases = [
        ("null", "null", 0),
        ("bool literal", "true", 0),
        ("variable", "foo", 0),
        ("function call", "foo(1, 2, 3)", 0),
        ("nested expression", "(42)", 1),
        ("int", "-10", 0),
        ("float", "-1.0e3", 0),
        ("object property dereference", "github.issue.label.name", 0),
        ("array element dereference", "labels.*", 0),
        ("index access", "arr[idx]", 0),
        ("! op", "!true", 0),
        ("< op", "0 < 1", 0),
        ("<= op", "0 <= 1", 0),
        ("> op", "0 > 1", 0),
        ("== op", "0 == 1", 0),
        ("!= op", "0 != 1", 0),
        ("&& op", "true && false", 0),
        ("|| op", "true || false", 0),
    ];
    for (what, input, offset) in cases {
        let parsed = parse_like_go(&format!("  {input}"));
        assert_eq!(parsed.errors, [], "{GO_PARSER_TESTS}: {what}");
        assert_eq!(
            parsed.expression.leading_token_span().start().to_usize(),
            offset + 2,
            "{GO_PARSER_TESTS}: {what}"
        );
    }
}

#[test]
fn go_test_parse_return_first_error_on_multiple_errors() {
    let parsed = parse_like_go(".");
    assert_eq!(parsed.errors.len(), 1, "{GO_PARSER_TESTS}");
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::UnrecognizedNumber,
        "{GO_PARSER_TESTS}"
    );
    assert_eq!(start_and_end(parsed.errors[0].span), (0, 1));
    let parsed = parse_like_go("(.)");
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::UnrecognizedNumber,
        "{GO_PARSER_TESTS}"
    );
    assert_eq!(start_and_end(parsed.errors[0].span), (1, 2));
    let parsed = parse_like_go("a.)");
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::UnexpectedTokenAfterDot {
            found: TokenKind::RightParenthesis
        },
        "{GO_PARSER_TESTS}"
    );
}

#[test]
fn go_test_schema_audit_expression_depth() {
    let cases = [
        ("49 not operators", format!("{}false", "!".repeat(49)), true),
        (
            "50 not operators",
            format!("{}false", "!".repeat(50)),
            false,
        ),
        (
            "49 property accesses",
            format!("github{}", ".x".repeat(49)),
            true,
        ),
        (
            "50 property accesses",
            format!("github{}", ".x".repeat(50)),
            false,
        ),
        (
            "49 index accesses",
            format!("github{}", "[0]".repeat(49)),
            true,
        ),
        (
            "50 index accesses",
            format!("github{}", "[0]".repeat(50)),
            false,
        ),
        (
            "49 nested functions",
            format!("{}'x'{}", "format(".repeat(49), ")".repeat(49)),
            true,
        ),
        (
            "50 nested functions",
            format!("{}'x'{}", "format(".repeat(50), ")".repeat(50)),
            false,
        ),
        (
            "mixed functions and logical operators",
            format!("{}'x'{}", "format('x'||".repeat(25), ")".repeat(25)),
            false,
        ),
        (
            "flattened or chain",
            format!("{}true", "true || ".repeat(60)),
            true,
        ),
        (
            "flattened and chain",
            format!("{}true", "true && ".repeat(60)),
            true,
        ),
        (
            "flattened parenthesized chain",
            format!("{}true{}", "true || (".repeat(60), ")".repeat(60)),
            true,
        ),
    ];
    for (what, input, valid) in cases {
        let parsed = parse_like_go(&input);
        assert_eq!(parsed.errors.is_empty(), valid, "{GO_DEPTH_TESTS}: {what}");
        for error in parsed.errors {
            assert_eq!(
                error.kind,
                SyntaxErrorKind::ExpressionDepthExceedsRunnerLimit { limit: 50 },
                "{GO_DEPTH_TESTS}: {what}"
            );
        }
    }
}

#[test]
fn the_runner_depth_error_points_at_the_first_token_of_the_deepest_node() {
    let input = format!("{}false", "!".repeat(50));
    let parsed = parse_like_go(&input);
    assert_eq!(start_and_end(parsed.errors[0].span), (50, 55));
    let input = format!("github{}", ".x".repeat(50));
    let parsed = parse_like_go(&input);
    assert_eq!(start_and_end(parsed.errors[0].span), (0, 6));
    let input = format!("{}false", "!(".repeat(50));
    let parsed = parse_like_go(&format!("{input}{}", ")".repeat(50)));
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::ExpressionDepthExceedsRunnerLimit { limit: 50 }
    );
    assert_eq!(parsed.errors[0].span.start().to_usize(), 100);
}

#[test]
fn every_node_has_a_span_over_its_source_text() {
    let text = "!(a.b[0] == f('x', 1.5)) || c.* && null";
    let parsed = parse_expression(text);
    assert_eq!(parsed.errors, []);
    let spans: Vec<_> = parsed
        .expression
        .self_and_descendants_in_preorder()
        .map(|expression| {
            &text[expression.span.start().to_usize()..expression.span.end().to_usize()]
        })
        .collect();
    assert_eq!(
        spans,
        [
            text,
            "!(a.b[0] == f('x', 1.5))",
            "(a.b[0] == f('x', 1.5))",
            "a.b[0] == f('x', 1.5)",
            "a.b[0]",
            "a.b",
            "a",
            "0",
            "f('x', 1.5)",
            "'x'",
            "1.5",
            "c.* && null",
            "c.*",
            "c",
            "null",
        ]
    );
}

#[test]
fn identifiers_keep_their_spelling_and_span() {
    let text = "GitHub.Event_Name";
    let parsed = parse_expression(text);
    let ExpressionKind::PropertyDereference { receiver, property } = &parsed.expression.kind else {
        panic!("{:?}", parsed.expression);
    };
    let ExpressionKind::ContextAccess(context) = &receiver.kind else {
        panic!("{receiver:?}");
    };
    assert_eq!(
        (context.spelling.as_str(), start_and_end(context.span)),
        ("GitHub", (0, 6))
    );
    assert_eq!(
        (property.spelling.as_str(), start_and_end(property.span)),
        ("Event_Name", (7, 17))
    );
    assert_eq!(property.case_insensitive_name(), "event_name");
}

#[test]
fn keywords_are_case_sensitive_and_calls_take_precedence_over_keywords() {
    assert_eq!(shape(&parse_expression("TRUE").expression), "true");
    assert!(matches!(
        parse_expression("TRUE").expression.kind,
        ExpressionKind::ContextAccess(_)
    ));
    assert_eq!(shape(&parse_expression("true()").expression), "(call true)");
    assert_eq!(
        shape(&parse_expression("NaN == Infinity").expression),
        "(== NaN inf)"
    );
    assert_eq!(
        shape(&parse_expression("nan == INFINITY").expression),
        "(== nan infinity)"
    );
    assert_eq!(shape(&parse_expression("NaN()").expression), "(call NaN)");
}

#[test]
fn bracket_wildcard_filters_like_dot_star() {
    assert_eq!(
        shape(&parse_expression("a[*].b").expression),
        "(. (.* a) b)"
    );
    let parsed = parse_expression("labels[*]");
    assert_eq!(parsed.errors, []);
    assert_eq!(start_and_end(parsed.expression.span), (0, 9));
    let unclosed = parse_expression("labels[*.name");
    assert_eq!(
        unclosed
            .errors
            .iter()
            .map(|error| &error.kind)
            .collect::<Vec<_>>(),
        [&SyntaxErrorKind::UnexpectedTokenInsteadOfClosingBracket {
            found: TokenKind::Dot
        }]
    );
}

#[test]
fn relational_operators_bind_tighter_than_equality_and_both_associate_to_the_left() {
    for (input, expected) in [
        (
            "true == false != null && true || false",
            "(|| (&& (!= (== true false) null) true) false)",
        ),
        ("a == b < c", "(== a (< b c))"),
        ("a < b == c", "(== (< a b) c)"),
        ("3 <= 2 < 1", "(< (<= 3 2) 1)"),
        ("a > b >= c", "(>= (> a b) c)"),
        ("a == b != c", "(!= (== a b) c)"),
        ("a != b == c < d", "(== (!= a b) (< c d))"),
        ("!a < b", "(< (! a) b)"),
        ("a < (b == c)", "(< a (== b c))"),
    ] {
        let parsed = parse_expression(input);
        assert_eq!(parsed.errors, [], "{input}");
        assert_eq!(shape(&parsed.expression), expected, "{input}");
    }
    for input in [
        format!("a{}", " == a".repeat(200)),
        format!("a{}", " < a".repeat(200)),
    ] {
        let parsed = parse_expression(&input);
        assert_eq!(
            parsed
                .errors
                .iter()
                .map(|error| &error.kind)
                .collect::<Vec<_>>(),
            [&SyntaxErrorKind::NestingDepthExceedsParserLimit { limit: 128 }]
        );
    }
}

#[test]
fn integer_literals_beyond_thirty_two_signed_bits_become_float_literals() {
    for (input, expected) in [
        ("2147483647", Some(i32::MAX)),
        ("-2147483648", Some(i32::MIN)),
        ("0x7fffffff", None),
        ("-0x80000000", None),
        ("2147483648", None),
        ("-2147483649", None),
        ("0x80000000", None),
        ("99999999999999999999", None),
    ] {
        assert_eq!(parse_integer_literal(input), expected, "{input}");
    }
    let parsed = parse_expression("1 + 2147483648");
    assert_eq!(parsed.errors[0].kind, SyntaxErrorKind::UnrecognizedNumber);
    assert_eq!(start_and_end(parsed.errors[0].span), (2, 3));
    let parsed = parse_expression("a == 2147483648");
    assert_eq!(parsed.errors, []);
    assert_eq!(shape(&parsed.expression), "(== a 2147483648.0)");
    assert_eq!(
        parse_expression("2147483648").expression.kind,
        ExpressionKind::FloatLiteral(2_147_483_648.0)
    );
    assert_eq!(
        parse_expression("2147483647").expression.kind,
        ExpressionKind::IntegerLiteral(i32::MAX)
    );
}

#[test]
fn float_literals_beyond_double_range_are_infinity() {
    let parsed = parse_expression("1e999");
    assert_eq!(parsed.errors, []);
    assert_eq!(shape(&parsed.expression), "inf");
    assert_eq!(shape(&parse_expression("1e-999").expression), "0.0");
}

#[test]
fn number_literals_take_the_runner_value() {
    for (input, expected) in [
        ("+1", "1.0"),
        (".5", "0.5"),
        ("1.", "1.0"),
        ("0x0f", "15.0"),
        ("0x0F", "15.0"),
        ("0o7", "7.0"),
        ("0o17", "15.0"),
        ("0123", "123"),
        ("1e309", "inf"),
        ("-Infinity", "-inf"),
        ("+Infinity", "inf"),
        ("-.0", "-0.0"),
        ("f(.5, 1)", "(call f 0.5 1)"),
        ("a[.5]", "([] a 0.5)"),
        ("!.5", "(! 0.5)"),
        ("a.b == .5", "(== (. a b) 0.5)"),
    ] {
        let parsed = parse_expression(input);
        assert_eq!(parsed.errors, [], "{input}");
        assert_eq!(shape(&parsed.expression), expected, "{input}");
    }
}

#[test]
fn number_literals_the_runner_rejects_are_unrecognized_numbers() {
    for (input, span) in [("-0xFF", (0, 5)), ("1x", (0, 2)), ("0o8", (0, 3))] {
        let parsed = parse_expression(input);
        assert_eq!(
            parsed
                .errors
                .iter()
                .map(|error| &error.kind)
                .collect::<Vec<_>>(),
            [&SyntaxErrorKind::UnrecognizedNumber],
            "{input}"
        );
        assert_eq!(start_and_end(parsed.errors[0].span), span, "{input}");
    }
}

#[test]
fn lexer_errors_take_priority_over_parser_errors() {
    let parsed = parse_like_go("foo( 1 ?");
    assert_eq!(parsed.errors.len(), 1);
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::UnexpectedCharacterInExpression { found: '?' }
    );
    assert_eq!(start_and_end(parsed.errors[0].span), (7, 8));
}

#[test]
fn trailing_tokens_are_counted_up_to_a_lexer_error() {
    let parsed = parse_like_go("a b c ?");
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::TokensAfterExpression {
            remaining: vec![TokenKind::Identifier, TokenKind::Identifier]
        }
    );
    assert_eq!(start_and_end(parsed.errors[0].span), (2, 3));
}

#[test]
fn the_best_tree_is_returned_with_the_first_error() {
    for (input, expected) in [
        ("a &&", "(&& a ?)"),
        ("f(1, ", "(call f 1 ?)"),
        ("f(1 2)", "(call f 1)"),
        ("(a]", "a"),
        ("x[0", "([] x 0)"),
        ("x.1", "x"),
        ("!", "(! ?)"),
        ("a <", "(< a ?)"),
        ("a.|| b", "a"),
        ("a.&& b", "a"),
        ("a || b.|| c", "(|| a b)"),
        ("a.== b", "a"),
        ("(a.[)", "a"),
        ("x[]", "([] x ?)"),
        ("(", "?"),
    ] {
        let parsed = parse_expression(input);
        assert_eq!(parsed.errors.len(), 1, "{input}");
        assert_eq!(shape(&parsed.expression), expected, "{input}");
    }
    let parsed = parse_expression("(a]");
    assert!(matches!(
        parsed.expression.kind,
        ExpressionKind::Grouping { .. }
    ));
    assert_eq!(start_and_end(parsed.expression.span), (0, 2));
}

#[test]
fn parsing_text_without_closing_braces_reports_errors_at_the_end_of_text() {
    let parsed = parse_expression("github.");
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::UnexpectedTokenAfterDot {
            found: TokenKind::EndOfExpression
        }
    );
    assert_eq!(start_and_end(parsed.errors[0].span), (7, 7));
    let parsed = parse_expression(" ");
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::UnexpectedTokenInsteadOfOperand {
            found: TokenKind::EndOfExpression
        }
    );
    let parsed = parse_expression("a }} b");
    assert_eq!(
        parsed.errors[0].kind,
        SyntaxErrorKind::ClosingBracesBeforeEndOfText
    );
}

#[test]
fn nesting_beyond_the_parser_limit_is_a_typed_error() {
    for input in [
        format!("{}a{}", "(".repeat(200), ")".repeat(200)),
        format!("{}a", "!".repeat(200)),
        format!("{}a", "a == ".repeat(200)),
        format!("a{}", "[0]".repeat(200)),
        format!("a{}", ".b".repeat(200)),
        format!("{}a{}", "f(".repeat(200), ")".repeat(200)),
    ] {
        let parsed = parse_expression(&input);
        assert_eq!(parsed.errors.len(), 1);
        assert_eq!(
            parsed.errors[0].kind,
            SyntaxErrorKind::NestingDepthExceedsParserLimit { limit: 128 }
        );
    }
}

#[test]
fn long_logical_chains_stay_flat() {
    let input = format!("{}true", "true && ".repeat(500));
    let parsed = parse_expression(&input);
    assert_eq!(parsed.errors, []);
    let ExpressionKind::LogicalChain { operands, .. } = &parsed.expression.kind else {
        panic!("{:?}", parsed.expression.kind);
    };
    assert_eq!(operands.len(), 501);
}

#[test]
fn errors_carry_the_expected_characters_and_token_kinds_as_data() {
    use crate::syntax_errors::{ExpectedCharacters, UnexpectedInput};
    let lexed = parse_like_go("1.x");
    assert_eq!(lexed.errors[0].kind, SyntaxErrorKind::UnrecognizedNumber);
    assert_eq!(lexed.errors[0].kind.expected_characters(), None);
    assert_eq!(lexed.errors[0].kind.expected_token_kinds(), []);
    let lexed = parse_like_go("'a");
    assert_eq!(
        lexed.errors[0].kind,
        SyntaxErrorKind::UnterminatedStringLiteral
    );
    assert_eq!(
        lexed.errors[0].kind.expected_characters(),
        Some(ExpectedCharacters::SingleQuote)
    );
    let lexed = parse_like_go("a &b");
    assert_eq!(
        lexed.errors[0].kind,
        SyntaxErrorKind::UnexpectedInputInAndOperator {
            found: UnexpectedInput::Character('b')
        }
    );
    let parsed = parse_like_go("a b");
    assert_eq!(parsed.errors[0].kind.expected_characters(), None);
    assert_eq!(
        parsed.errors[0].kind.expected_token_kinds(),
        [TokenKind::EndOfExpression]
    );
    let parsed = parse_like_go("a.(");
    assert_eq!(
        parsed.errors[0].kind.expected_token_kinds(),
        [TokenKind::Identifier, TokenKind::Star]
    );
}
