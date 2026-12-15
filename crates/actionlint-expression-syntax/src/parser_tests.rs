use crate::parser::{
    ParsedExpression, parse_expression, parse_expression_terminated_by_closing_braces,
    parse_integer_literal,
};
use crate::syntax_errors::SyntaxErrorKind;
use crate::syntax_tree::{
    ComparisonOperator, Expression, ExpressionKind, Identifier, LogicalOperator,
};
use crate::tokens::TokenKind;

const GO_PARSER_TESTS: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/expressions/syntax/expr_parser_test.go";
const GO_DEPTH_TESTS: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/expressions/typecheck/schema_contract_audit_test.go";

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
        similar_asserts::assert_eq!(actual: parsed.errors, expected: [], "{GO_PARSER_TESTS}: {what}");
        similar_asserts::assert_eq!(
            actual: shape(&parsed.expression),
            expected: expected,
            "{GO_PARSER_TESTS}: {what}"
        );
    }
}

/// The Go parser reports an expression that ends too early at its end. GitHub names the last
/// token, so these cases start there: run 49587819243 reported "Unexpected end of expression:
/// '=='. Located at position 3 within expression: 1 ==".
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
            5,
        ),
        (
            "missing operand in && operator",
            "true &&",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            5,
        ),
        (
            "missing operand in < operator",
            "0 <",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            2,
        ),
        (
            "missing operand in <= operator",
            "0 <=",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            2,
        ),
        (
            "missing operand in > operator",
            "0 >",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            2,
        ),
        (
            "missing operand in >= operator",
            "0 >=",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            2,
        ),
        (
            "missing operand in == operator",
            "0 ==",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            2,
        ),
        (
            "missing operand in != operator",
            "0 !=",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            2,
        ),
        (
            "missing operand after ! operator",
            "!",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            0,
        ),
        (
            "missing operand after . operator",
            "foo.",
            UnexpectedTokenAfterDot {
                found: EndOfExpression,
            },
            3,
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
            4,
        ),
        (
            "broken index access part2",
            "foo[",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            3,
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
            1,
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
            3,
        ),
        (
            "unexpected end of input while function call part2",
            "foo(0",
            UnexpectedTokenInFunctionArguments {
                found: EndOfExpression,
            },
            4,
        ),
        (
            "unexpected end of input while function call part3",
            "foo(0,",
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            5,
        ),
        (
            "unexpected end of input while function call part4",
            "foo(0, a",
            UnexpectedTokenInFunctionArguments {
                found: EndOfExpression,
            },
            7,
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
        similar_asserts::assert_eq!(actual: parsed.errors.len(), expected: 1, "{GO_PARSER_TESTS}: {what}");
        similar_asserts::assert_eq!(actual: parsed.errors[0].kind, expected: kind, "{GO_PARSER_TESTS}: {what}");
        similar_asserts::assert_eq!(
            actual: parsed.errors[0].span.start().to_usize(),
            expected: start,
            "{GO_PARSER_TESTS}: {what}"
        );
    }
}

#[test]
fn go_test_parse_expression_number_literals_error() {
    similar_asserts::assert_eq!(
        actual: parse_integer_literal("abc"),
        expected: None,
        "{GO_PARSER_TESTS}"
    );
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
        similar_asserts::assert_eq!(actual: parsed.errors, expected: [], "{GO_PARSER_TESTS}: {what}");
        similar_asserts::assert_eq!(
            actual: parsed.expression.leading_token_span().start().to_usize(),
            expected: offset + 2,
            "{GO_PARSER_TESTS}: {what}"
        );
    }
}

#[test]
fn go_test_parse_return_first_error_on_multiple_errors() {
    let parsed = parse_like_go(".");
    similar_asserts::assert_eq!(actual: parsed.errors.len(), expected: 1, "{GO_PARSER_TESTS}");
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::UnrecognizedNumber,
        "{GO_PARSER_TESTS}"
    );
    similar_asserts::assert_eq!(actual: start_and_end(parsed.errors[0].span), expected: (0, 1));
    let parsed = parse_like_go("(.)");
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::UnrecognizedNumber,
        "{GO_PARSER_TESTS}"
    );
    similar_asserts::assert_eq!(actual: start_and_end(parsed.errors[0].span), expected: (1, 2));
    let parsed = parse_like_go("a.)");
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::UnexpectedTokenAfterDot {
            found: TokenKind::RightParenthesis
        },
        "{GO_PARSER_TESTS}"
    );
}

#[test]
fn go_test_schema_audit_expression_depth() {
    let within_the_limit: &[SyntaxErrorKind] = &[];
    let beyond_the_limit: &[SyntaxErrorKind] =
        &[SyntaxErrorKind::ExpressionDepthExceedsRunnerLimit { limit: 50 }];
    let cases = [
        (
            "49 not operators",
            format!("{}false", "!".repeat(49)),
            within_the_limit,
        ),
        (
            "50 not operators",
            format!("{}false", "!".repeat(50)),
            beyond_the_limit,
        ),
        (
            "49 property accesses",
            format!("github{}", ".x".repeat(49)),
            within_the_limit,
        ),
        (
            "50 property accesses",
            format!("github{}", ".x".repeat(50)),
            beyond_the_limit,
        ),
        (
            "49 index accesses",
            format!("github{}", "[0]".repeat(49)),
            within_the_limit,
        ),
        (
            "50 index accesses",
            format!("github{}", "[0]".repeat(50)),
            beyond_the_limit,
        ),
        (
            "49 nested functions",
            format!("{}'x'{}", "format(".repeat(49), ")".repeat(49)),
            within_the_limit,
        ),
        (
            "50 nested functions",
            format!("{}'x'{}", "format(".repeat(50), ")".repeat(50)),
            beyond_the_limit,
        ),
        (
            "mixed functions and logical operators",
            format!("{}'x'{}", "format('x'||".repeat(25), ")".repeat(25)),
            beyond_the_limit,
        ),
        (
            "flattened or chain",
            format!("{}true", "true || ".repeat(60)),
            within_the_limit,
        ),
        (
            "flattened and chain",
            format!("{}true", "true && ".repeat(60)),
            within_the_limit,
        ),
        (
            "flattened parenthesized chain",
            format!("{}true{}", "true || (".repeat(60), ")".repeat(60)),
            within_the_limit,
        ),
    ];
    for (what, input, expected_error_kinds) in cases {
        let parsed = parse_like_go(&input);
        similar_asserts::assert_eq!(
            actual: parsed
                .errors
                .into_iter()
                .map(|error| error.kind)
                .collect::<Vec<_>>(),
            expected: expected_error_kinds,
            "{GO_DEPTH_TESTS}: {what}"
        );
    }
}

#[test]
fn the_runner_depth_error_points_at_the_first_token_of_the_deepest_node() {
    let input = format!("{}false", "!".repeat(50));
    let parsed = parse_like_go(&input);
    similar_asserts::assert_eq!(actual: start_and_end(parsed.errors[0].span), expected: (50, 55));
    let input = format!("github{}", ".x".repeat(50));
    let parsed = parse_like_go(&input);
    similar_asserts::assert_eq!(actual: start_and_end(parsed.errors[0].span), expected: (0, 6));
    let input = format!("{}false", "!(".repeat(50));
    let parsed = parse_like_go(&format!("{input}{}", ")".repeat(50)));
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::ExpressionDepthExceedsRunnerLimit { limit: 50 }
    );
    similar_asserts::assert_eq!(actual: parsed.errors[0].span.start().to_usize(), expected: 100);
}

#[test]
fn every_node_has_a_span_over_its_source_text() {
    let text = "!(a.b[0] == f('x', 1.5)) || c.* && null";
    let parsed = parse_expression(text);
    similar_asserts::assert_eq!(actual: parsed.errors, expected: []);
    let spans: Vec<_> = parsed
        .expression
        .self_and_descendants_in_preorder()
        .map(|expression| {
            &text[expression.span.start().to_usize()..expression.span.end().to_usize()]
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: spans,
        expected: [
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
    similar_asserts::assert_eq!(
        actual: (context.spelling.as_str(), start_and_end(context.span)),
        expected: ("GitHub", (0, 6))
    );
    similar_asserts::assert_eq!(
        actual: (property.spelling.as_str(), start_and_end(property.span)),
        expected: ("Event_Name", (7, 17))
    );
    similar_asserts::assert_eq!(actual: property.case_insensitive_name(), expected: "event_name");
}

#[test]
fn keywords_are_case_sensitive_and_calls_take_precedence_over_keywords() {
    let upper_case_keyword = parse_expression("TRUE").expression;
    similar_asserts::assert_eq!(
        actual: upper_case_keyword.kind,
        expected: ExpressionKind::ContextAccess(Identifier {
            spelling: "TRUE".to_owned(),
            span: upper_case_keyword.span,
        }),
    );
    similar_asserts::assert_eq!(
        actual: [
            "TRUE",
            "true()",
            "NaN == Infinity",
            "nan == INFINITY",
            "NaN()",
        ]
        .map(|input| shape(&parse_expression(input).expression)),
        expected: [
            "true",
            "(call true)",
            "(== NaN inf)",
            "(== nan infinity)",
            "(call NaN)",
        ],
    );
}

#[test]
fn bracket_wildcard_filters_like_dot_star() {
    similar_asserts::assert_eq!(
        actual: shape(&parse_expression("a[*].b").expression),
        expected: "(. (.* a) b)"
    );
    let parsed = parse_expression("labels[*]");
    similar_asserts::assert_eq!(actual: parsed.errors, expected: []);
    similar_asserts::assert_eq!(actual: start_and_end(parsed.expression.span), expected: (0, 9));
    let unclosed = parse_expression("labels[*.name");
    similar_asserts::assert_eq!(
        actual: unclosed
            .errors
            .iter()
            .map(|error| &error.kind)
            .collect::<Vec<_>>(),
        expected: [&SyntaxErrorKind::UnexpectedTokenInsteadOfClosingBracket {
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
        similar_asserts::assert_eq!(actual: parsed.errors, expected: [], "{input}");
        similar_asserts::assert_eq!(actual: shape(&parsed.expression), expected: expected, "{input}");
    }
    for input in [
        format!("a{}", " == a".repeat(200)),
        format!("a{}", " < a".repeat(200)),
    ] {
        let parsed = parse_expression(&input);
        similar_asserts::assert_eq!(
            actual: parsed
                .errors
                .iter()
                .map(|error| &error.kind)
                .collect::<Vec<_>>(),
            expected: [&SyntaxErrorKind::NestingDepthExceedsParserLimit { limit: 128 }]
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
        similar_asserts::assert_eq!(actual: parse_integer_literal(input), expected: expected, "{input}");
    }
    let parsed = parse_expression("1 + 2147483648");
    similar_asserts::assert_eq!(actual: parsed.errors[0].kind, expected: SyntaxErrorKind::UnrecognizedNumber);
    similar_asserts::assert_eq!(actual: start_and_end(parsed.errors[0].span), expected: (2, 3));
    let parsed = parse_expression("a == 2147483648");
    similar_asserts::assert_eq!(actual: parsed.errors, expected: []);
    similar_asserts::assert_eq!(actual: shape(&parsed.expression), expected: "(== a 2147483648.0)");
    similar_asserts::assert_eq!(
        actual: parse_expression("2147483648").expression.kind,
        expected: ExpressionKind::FloatLiteral(2_147_483_648.0)
    );
    similar_asserts::assert_eq!(
        actual: parse_expression("2147483647").expression.kind,
        expected: ExpressionKind::IntegerLiteral(i32::MAX)
    );
}

#[test]
fn a_float_literal_beyond_the_double_range_is_an_error_and_one_below_it_is_zero() {
    similar_asserts::assert_eq!(
        actual: parse_expression("1e999")
            .errors
            .into_iter()
            .map(|error| error.kind)
            .collect::<Vec<_>>(),
        expected: [SyntaxErrorKind::NumberOutsideTheDoubleRange]
    );
    similar_asserts::assert_eq!(actual: shape(&parse_expression("1e-999").expression), expected: "0.0");
}

#[test]
fn the_runner_position_counts_utf16_code_units_from_1_after_leading_whitespace() {
    for (text, offset, expected) in [
        ("1 ==", 2, 3),
        (" 1 == ", 3, 3),
        ("1e999", 0, 1),
        ("  'é' == x", 10, 8),
        ("'😀' == x", 10, 9),
        (" 1 == ", 6, 5),
        ("  x", 0, 1),
    ] {
        similar_asserts::assert_eq!(
            actual: crate::syntax_errors::runner_position_in_expression(text, offset),
            expected: expected,
            "{text:?} at {offset}"
        );
    }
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
        ("-Infinity", "-inf"),
        ("+Infinity", "inf"),
        ("-.0", "-0.0"),
        ("f(.5, 1)", "(call f 0.5 1)"),
        ("a[.5]", "([] a 0.5)"),
        ("!.5", "(! 0.5)"),
        ("a.b == .5", "(== (. a b) 0.5)"),
    ] {
        let parsed = parse_expression(input);
        similar_asserts::assert_eq!(actual: parsed.errors, expected: [], "{input}");
        similar_asserts::assert_eq!(actual: shape(&parsed.expression), expected: expected, "{input}");
    }
}

#[test]
fn lexer_errors_take_priority_over_parser_errors() {
    let parsed = parse_like_go("foo( 1 ?");
    similar_asserts::assert_eq!(actual: parsed.errors.len(), expected: 1);
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::UnexpectedCharacterInExpression { found: '?' }
    );
    similar_asserts::assert_eq!(actual: start_and_end(parsed.errors[0].span), expected: (7, 8));
}

#[test]
fn trailing_tokens_are_counted_up_to_a_lexer_error() {
    let parsed = parse_like_go("a b c ?");
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::TokensAfterExpression {
            remaining: vec![TokenKind::Identifier, TokenKind::Identifier]
        }
    );
    similar_asserts::assert_eq!(actual: start_and_end(parsed.errors[0].span), expected: (2, 3));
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
        similar_asserts::assert_eq!(
            actual: (parsed.errors.len(), shape(&parsed.expression).as_str()),
            expected: (1, expected),
            "{input}"
        );
    }
    let input = "(a]";
    let parsed = parse_expression(input);
    let ExpressionKind::Grouping { inner } = &parsed.expression.kind else {
        panic!("{:?}", parsed.expression);
    };
    similar_asserts::assert_eq!(
        actual: [parsed.expression.span, inner.span].map(|span| {
            let (start, end) = start_and_end(span);
            &input[start..end]
        }),
        expected: ["(a", "a"],
    );
}

#[test]
fn parsing_text_without_closing_braces_reports_an_early_end_at_the_last_token() {
    let parsed = parse_expression("github.");
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::UnexpectedTokenAfterDot {
            found: TokenKind::EndOfExpression
        }
    );
    similar_asserts::assert_eq!(actual: start_and_end(parsed.errors[0].span), expected: (6, 7));
    let parsed = parse_expression(" ");
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::UnexpectedTokenInsteadOfOperand {
            found: TokenKind::EndOfExpression
        }
    );
    let parsed = parse_expression("a }} b");
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind,
        expected: SyntaxErrorKind::ClosingBracesBeforeEndOfText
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
        similar_asserts::assert_eq!(actual: parsed.errors.len(), expected: 1);
        similar_asserts::assert_eq!(
            actual: parsed.errors[0].kind,
            expected: SyntaxErrorKind::NestingDepthExceedsParserLimit { limit: 128 }
        );
    }
}

#[test]
fn long_logical_chains_stay_flat() {
    let input = format!("{}true", "true && ".repeat(500));
    let parsed = parse_expression(&input);
    similar_asserts::assert_eq!(actual: parsed.errors, expected: []);
    let ExpressionKind::LogicalChain { operands, .. } = &parsed.expression.kind else {
        panic!("{:?}", parsed.expression.kind);
    };
    similar_asserts::assert_eq!(actual: operands.len(), expected: 501);
}

#[test]
fn errors_carry_the_expected_characters_and_token_kinds_as_data() {
    use crate::syntax_errors::{ExpectedCharacters, UnexpectedInput};
    let lexed = parse_like_go("1.x");
    similar_asserts::assert_eq!(actual: lexed.errors[0].kind, expected: SyntaxErrorKind::UnrecognizedNumber);
    similar_asserts::assert_eq!(actual: lexed.errors[0].kind.expected_characters(), expected: None);
    similar_asserts::assert_eq!(actual: lexed.errors[0].kind.expected_token_kinds(), expected: []);
    let lexed = parse_like_go("'a");
    similar_asserts::assert_eq!(
        actual: lexed.errors[0].kind,
        expected: SyntaxErrorKind::UnterminatedStringLiteral
    );
    similar_asserts::assert_eq!(
        actual: lexed.errors[0].kind.expected_characters(),
        expected: Some(ExpectedCharacters::SingleQuote)
    );
    let lexed = parse_like_go("a &b");
    similar_asserts::assert_eq!(
        actual: lexed.errors[0].kind,
        expected: SyntaxErrorKind::UnexpectedInputInAndOperator {
            found: UnexpectedInput::Character('b')
        }
    );
    let parsed = parse_like_go("a b");
    similar_asserts::assert_eq!(actual: parsed.errors[0].kind.expected_characters(), expected: None);
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind.expected_token_kinds(),
        expected: [TokenKind::EndOfExpression]
    );
    let parsed = parse_like_go("a.(");
    similar_asserts::assert_eq!(
        actual: parsed.errors[0].kind.expected_token_kinds(),
        expected: [TokenKind::Identifier, TokenKind::Star]
    );
}
