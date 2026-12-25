use crate::syntax::lexer::{ExpressionTermination, Lexer};
use crate::syntax::syntax_errors::{SyntaxError, SyntaxErrorKind, UnexpectedInput};
use crate::syntax::tokens::{Token, TokenKind};

const GO_LEXER_TESTS: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/expressions/syntax/expr_lexer_test.go";

#[derive(Clone, Debug, PartialEq, Eq)]
struct LexedExpression {
    tokens: Vec<Token>,
    error: Option<SyntaxError>,
}

fn lex_until_end_of_expression(text: &str, termination: ExpressionTermination) -> LexedExpression {
    let mut lexer = Lexer::new(text, termination);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next_token();
        if let Some(error) = lexer.take_first_error() {
            return LexedExpression {
                tokens,
                error: Some(error),
            };
        }
        tokens.push(token);
        if token.kind == TokenKind::EndOfExpression {
            return LexedExpression {
                tokens,
                error: None,
            };
        }
    }
}

fn lex_like_go(text: &str) -> LexedExpression {
    lex_until_end_of_expression(text, ExpressionTermination::ClosingBraces)
}

fn token_texts<'text>(text: &'text str, lexed: &LexedExpression) -> Vec<&'text str> {
    lexed
        .tokens
        .iter()
        .map(|token| &text[token.span.start().to_usize()..token.span.end().to_usize()])
        .collect()
}

#[test]
fn go_test_lex_one_token() {
    use TokenKind::*;
    let cases = [
        ("identifier", "foo", Identifier),
        ("identifier with _", "foo_bar", Identifier),
        ("identifier with -", "foo_bar", Identifier),
        ("identifier with _ and -", "foo_bar-piyo", Identifier),
        ("_", "_", Identifier),
        ("_-", "_-", Identifier),
        ("null", "null", Identifier),
        ("bool", "true", Identifier),
        ("string", "'hello world'", StringLiteral),
        ("empty string", "''", StringLiteral),
        ("string with escapes", "'''hello''world'''", StringLiteral),
        (
            "string with braces",
            "'braces {in} string {{is}} ok!'",
            StringLiteral,
        ),
        (
            "string with non-ascii chars",
            "'こんにちは＼(^o^)／世界😊'",
            StringLiteral,
        ),
        ("int", "42", IntegerLiteral),
        ("zero", "0", IntegerLiteral),
        ("negative int", "-42", IntegerLiteral),
        ("negative zero", "-0", IntegerLiteral),
        ("hex int", "0x1e", FloatLiteral),
        ("hex int part2", "0xf", FloatLiteral),
        ("hex int with upper case", "0x1E", FloatLiteral),
        ("hex int part3", "0xa", FloatLiteral),
        ("hex zero", "0x0", FloatLiteral),
        ("float", "1.0", FloatLiteral),
        ("float smaller than 1", "0.123", FloatLiteral),
        ("float zero", "0.0", FloatLiteral),
        ("float exp part", "1.0e3", FloatLiteral),
        ("float exp part with upper E", "1.0E3", FloatLiteral),
        ("float negative exp part", "1.0e-99", FloatLiteral),
        (
            "float negative exp part with upper E",
            "1.0E-99",
            FloatLiteral,
        ),
        ("float positive exp part", "1.0e+99", FloatLiteral),
        (
            "float positive exp part with upper E",
            "1.0E+99",
            FloatLiteral,
        ),
        ("int with positive exp part", "3e+42", FloatLiteral),
        ("int with zero-padded exp part", "1e01", FloatLiteral),
        ("float with zero-padded exp part", "1.0e01", FloatLiteral),
        (
            "int with zero-padded positive exp part",
            "1e+01",
            FloatLiteral,
        ),
        (
            "int with zero-padded negative exp part",
            "1e-01",
            FloatLiteral,
        ),
        ("float zero with negative exp part", "0.0e-99", FloatLiteral),
        ("float zero exp part", "1.0e0", FloatLiteral),
        ("int with exp part", "3e42", FloatLiteral),
        ("int with exp part with big E", "3E42", FloatLiteral),
        ("int zero with exp part", "0e42", FloatLiteral),
        ("int with zero exp part", "3e0", FloatLiteral),
        ("int with negative exp part", "3e-9", FloatLiteral),
        ("left paren", "(", LeftParenthesis),
        ("right paren", ")", RightParenthesis),
        ("left bracket", "[", LeftBracket),
        ("right bracket", "]", RightBracket),
        ("not operator", "!", Not),
        ("less", "<", Less),
        ("less equal", "<=", LessOrEqual),
        ("greater", ">", Greater),
        ("greater equal", ">=", GreaterOrEqual),
        ("equal operator", "==", Equal),
        ("not equal operator", "!=", NotEqual),
        ("and operator", "&&", And),
        ("or operator", "||", Or),
        ("array access", "*", Star),
    ];
    for (what, input, kind) in cases {
        let text = format!("{input}}}}}");
        let lexed = lex_like_go(&text);
        similar_asserts::assert_eq!(actual: lexed.error, expected: None, "{GO_LEXER_TESTS}: {what}");
        let kinds: Vec<_> = lexed.tokens.iter().map(|token| token.kind).collect();
        similar_asserts::assert_eq!(actual: kinds, expected: [kind, EndOfExpression], "{GO_LEXER_TESTS}: {what}");
        similar_asserts::assert_eq!(
            actual: token_texts(&text, &lexed),
            expected: [input, "}}"],
            "{GO_LEXER_TESTS}: {what}"
        );
        similar_asserts::assert_eq!(
            actual: lexed.tokens[1].span.end().to_usize(),
            expected: text.len(),
            "{GO_LEXER_TESTS}: {what}"
        );
    }
}

#[test]
fn go_test_lex_expression() {
    use TokenKind::*;
    let cases: [(&str, &str, &[TokenKind], &[&str]); 12] = [
        (
            "property dereference",
            "github.action_path",
            &[Identifier, Dot, Identifier],
            &["github", ".", "action_path"],
        ),
        (
            "property dereference with -",
            "job.services.foo-bar.id",
            &[
                Identifier, Dot, Identifier, Dot, Identifier, Dot, Identifier,
            ],
            &["job", ".", "services", ".", "foo-bar", ".", "id"],
        ),
        (
            "index syntax",
            "github['sha']",
            &[Identifier, LeftBracket, StringLiteral, RightBracket],
            &["github", "[", "'sha'", "]"],
        ),
        (
            "array elements dereference",
            "labels.*.name",
            &[Identifier, Dot, Star, Dot, Identifier],
            &["labels", ".", "*", ".", "name"],
        ),
        (
            "startsWith",
            "startsWith('hello, world', 'hello')",
            &[
                Identifier,
                LeftParenthesis,
                StringLiteral,
                Comma,
                StringLiteral,
                RightParenthesis,
            ],
            &["startsWith", "(", "'hello, world'", ",", "'hello'", ")"],
        ),
        (
            "join",
            "join(labels.*.name, ', ')",
            &[
                Identifier,
                LeftParenthesis,
                Identifier,
                Dot,
                Star,
                Dot,
                Identifier,
                Comma,
                StringLiteral,
                RightParenthesis,
            ],
            &[
                "join", "(", "labels", ".", "*", ".", "name", ",", "', '", ")",
            ],
        ),
        (
            "success",
            "success()",
            &[Identifier, LeftParenthesis, RightParenthesis],
            &["success", "(", ")"],
        ),
        (
            "operator twice",
            "!!success()",
            &[Not, Not, Identifier, LeftParenthesis, RightParenthesis],
            &["!", "!", "success", "(", ")"],
        ),
        (
            "nested expression",
            "((a || b) && (c || d))",
            &[
                LeftParenthesis,
                LeftParenthesis,
                Identifier,
                Or,
                Identifier,
                RightParenthesis,
                And,
                LeftParenthesis,
                Identifier,
                Or,
                Identifier,
                RightParenthesis,
                RightParenthesis,
            ],
            &[
                "(", "(", "a", "||", "b", ")", "&&", "(", "c", "||", "d", ")", ")",
            ],
        ),
        (
            "equal expression",
            "0 == 1",
            &[IntegerLiteral, Equal, IntegerLiteral],
            &["0", "==", "1"],
        ),
        (
            "skip white spaces",
            " \ta .b .c\tx ( 'foo bar' ,\t42\t) [ true ]\t",
            &[
                Identifier,
                Dot,
                Identifier,
                Dot,
                Identifier,
                Identifier,
                LeftParenthesis,
                StringLiteral,
                Comma,
                IntegerLiteral,
                RightParenthesis,
                LeftBracket,
                Identifier,
                RightBracket,
            ],
            &[
                "a",
                ".",
                "b",
                ".",
                "c",
                "x",
                "(",
                "'foo bar'",
                ",",
                "42",
                ")",
                "[",
                "true",
                "]",
            ],
        ),
        ("empty expression", "", &[], &[]),
    ];
    for (what, input, kinds, values) in cases {
        let text = format!("{input}}}}}");
        let lexed = lex_like_go(&text);
        similar_asserts::assert_eq!(actual: lexed.error, expected: None, "{GO_LEXER_TESTS}: {what}");
        let mut expected_kinds = kinds.to_vec();
        expected_kinds.push(EndOfExpression);
        let mut expected_values = values.to_vec();
        expected_values.push("}}");
        let lexed_kinds: Vec<_> = lexed.tokens.iter().map(|token| token.kind).collect();
        similar_asserts::assert_eq!(actual: lexed_kinds, expected: expected_kinds, "{GO_LEXER_TESTS}: {what}");
        similar_asserts::assert_eq!(
            actual: token_texts(&text, &lexed),
            expected: expected_values,
            "{GO_LEXER_TESTS}: {what}"
        );
    }
}

#[test]
fn go_test_lex_expression_error() {
    use SyntaxErrorKind::*;
    use UnexpectedInput::{Character, EndOfInput};
    let cases = [
        (
            "unknown char",
            "?",
            UnexpectedCharacterInExpression { found: '?' },
            ("", "?"),
        ),
        ("unexpected EOF", "42", UnexpectedEndOfInput, ("42", "")),
        ("empty string", "", UnexpectedEndOfInput, ("", "")),
        (
            "broken string literal",
            "'foo bar",
            UnterminatedStringLiteral,
            ("'foo bar", ""),
        ),
        (
            "broken string literal with escape",
            "'foo bar''",
            UnterminatedStringLiteral,
            ("'foo bar''", ""),
        ),
        ("invalid char after -", "-a", UnrecognizedNumber, ("", "-a")),
        ("EOF after -", "-", UnrecognizedNumber, ("", "-")),
        ("invalid char after 0", "0d", UnrecognizedNumber, ("", "0d")),
        (
            "invalid char after number",
            "123d",
            UnrecognizedNumber,
            ("", "123d"),
        ),
        (
            "invalid char in exponent part of float",
            "1.0e_",
            UnrecognizedNumber,
            ("", "1.0e_"),
        ),
        (
            "no number after - in exponent part",
            "1.0e-",
            UnrecognizedNumber,
            ("", "1.0e-"),
        ),
        (
            "no number after + in exponent part",
            "1.0e+",
            UnrecognizedNumber,
            ("", "1.0e+"),
        ),
        (
            "invalid char in exponent part after +",
            "1.0e+_",
            UnrecognizedNumber,
            ("", "1.0e+_"),
        ),
        (
            "invalid char in hex int",
            "0xg",
            UnrecognizedNumber,
            ("", "0xg"),
        ),
        (
            "unexpected EOF after 0x",
            "0x",
            UnrecognizedNumber,
            ("", "0x"),
        ),
        (
            "invalid char at end of input",
            "'in {string} it {{is}} ok'}_",
            UnexpectedInputInClosingBraces {
                found: Character('_'),
            },
            ("'in {string} it {{is}} ok'", "}_"),
        ),
        (
            "invalid char after =",
            "=3",
            UnexpectedInputInEqualityOperator {
                found: Character('3'),
            },
            ("", "=3"),
        ),
        (
            "invalid char after &",
            "&3",
            UnexpectedInputInAndOperator {
                found: Character('3'),
            },
            ("", "&3"),
        ),
        (
            "invalid char after |",
            "|3",
            UnexpectedInputInOrOperator {
                found: Character('3'),
            },
            ("", "|3"),
        ),
        (
            "unexpected EOF while lexing int",
            "0x",
            UnrecognizedNumber,
            ("", "0x"),
        ),
        (
            "unexpected EOF while lexing exponent of float",
            "0.1e",
            UnrecognizedNumber,
            ("", "0.1e"),
        ),
        (
            "unexpected EOF while lexing end marker",
            "}",
            UnexpectedInputInClosingBraces { found: EndOfInput },
            ("", "}"),
        ),
        (
            "unexpected EOF while lexing == operator",
            "=",
            UnexpectedInputInEqualityOperator { found: EndOfInput },
            ("", "="),
        ),
        (
            "unexpected EOF while lexing && operator",
            "&",
            UnexpectedInputInAndOperator { found: EndOfInput },
            ("", "&"),
        ),
        (
            "unexpected EOF while lexing || operator",
            "|",
            UnexpectedInputInOrOperator { found: EndOfInput },
            ("", "|"),
        ),
        ("empty string", "", UnexpectedEndOfInput, ("", "")),
        (
            "special note for string literals with double quotes",
            "\"hello\"",
            UnexpectedCharacterInExpression { found: '"' },
            ("", "\""),
        ),
        (
            "invalid char after hex number",
            "0x1fz",
            UnrecognizedNumber,
            ("", "0x1fz"),
        ),
        (
            "negative hex int",
            "-0x1e",
            UnrecognizedNumber,
            ("", "-0x1e"),
        ),
        ("dot operator", ".", UnrecognizedNumber, ("", ".")),
    ];
    for (what, input, kind, text_before_and_under_the_span) in cases {
        let Some(error) = lex_like_go(input).error else {
            panic!("{GO_LEXER_TESTS}: {what}: no error");
        };
        let (start, end) = (error.span.start().to_usize(), error.span.end().to_usize());
        similar_asserts::assert_eq!(
            actual: (error.kind, (&input[..start], &input[start..end])),
            expected: (kind, text_before_and_under_the_span),
            "{GO_LEXER_TESTS}: {what}"
        );
    }
}

#[test]
fn go_lexer_errors_that_the_runner_accepts_as_numbers() {
    use TokenKind::{FloatLiteral, IntegerLiteral};
    let cases = [
        (
            "invalid char in fraction part of float",
            "1.e1",
            FloatLiteral,
        ),
        (
            "unexpected EOF while lexing fraction of float",
            "0.",
            FloatLiteral,
        ),
        ("integer starts with zero", "0123", IntegerLiteral),
        ("hex integer starts with zero", "0x0123", FloatLiteral),
        (
            "hex integer starts with zero and followed by e",
            "0x0e1",
            FloatLiteral,
        ),
        ("integer part lacks in float number", "-.0", FloatLiteral),
        ("fraction part lacks in float number", "0.e1", FloatLiteral),
        ("leading dot", ".5", FloatLiteral),
        ("trailing dot", "1.", FloatLiteral),
        ("plus sign", "+1", FloatLiteral),
        ("lower case hex", "0x0f", FloatLiteral),
        ("octal", "0o7", FloatLiteral),
        (
            "integer beyond thirty two bits",
            "2147483648",
            IntegerLiteral,
        ),
        ("negative infinity", "-Infinity", FloatLiteral),
        ("positive infinity", "+Infinity", FloatLiteral),
    ];
    for (what, input, kind) in cases {
        let lexed = lex_until_end_of_expression(input, ExpressionTermination::EndOfText);
        similar_asserts::assert_eq!(actual: lexed.error, expected: None, "{GO_LEXER_TESTS}: {what}");
        let kinds: Vec<_> = lexed.tokens.iter().map(|token| token.kind).collect();
        similar_asserts::assert_eq!(
            actual: kinds,
            expected: [kind, TokenKind::EndOfExpression],
            "{GO_LEXER_TESTS}: {what}"
        );
        similar_asserts::assert_eq!(
            actual: token_texts(input, &lexed),
            expected: [input, ""],
            "{GO_LEXER_TESTS}: {what}"
        );
    }
}

#[test]
fn a_leading_dot_starts_a_number_only_where_an_operand_may_start() {
    use TokenKind::*;
    let cases: [(&str, &[TokenKind], &[&str]); 5] = [
        (
            "f(.5)",
            &[Identifier, LeftParenthesis, FloatLiteral, RightParenthesis],
            &["f", "(", ".5", ")"],
        ),
        (
            "f(1,.5)",
            &[
                Identifier,
                LeftParenthesis,
                IntegerLiteral,
                Comma,
                FloatLiteral,
                RightParenthesis,
            ],
            &["f", "(", "1", ",", ".5", ")"],
        ),
        (
            "a == .5",
            &[Identifier, Equal, FloatLiteral],
            &["a", "==", ".5"],
        ),
        ("a.b", &[Identifier, Dot, Identifier], &["a", ".", "b"]),
        (
            "a[0].b",
            &[
                Identifier,
                LeftBracket,
                IntegerLiteral,
                RightBracket,
                Dot,
                Identifier,
            ],
            &["a", "[", "0", "]", ".", "b"],
        ),
    ];
    for (input, kinds, texts) in cases {
        let lexed = lex_until_end_of_expression(input, ExpressionTermination::EndOfText);
        similar_asserts::assert_eq!(actual: lexed.error, expected: None, "{input}");
        let mut expected_kinds = kinds.to_vec();
        expected_kinds.push(EndOfExpression);
        let mut expected_texts = texts.to_vec();
        expected_texts.push("");
        let lexed_kinds: Vec<_> = lexed.tokens.iter().map(|token| token.kind).collect();
        similar_asserts::assert_eq!(actual: lexed_kinds, expected: expected_kinds, "{input}");
        similar_asserts::assert_eq!(actual: token_texts(input, &lexed), expected: expected_texts, "{input}");
    }
}

/// GitHub run 49587776384 rejected `${{ 1e999 }}` at load: "Unexpected symbol: '1e999'". The
/// runner reads it as infinity.
#[test]
fn a_number_beyond_the_double_range_is_one_error_and_infinity_is_a_number() {
    for (input, span_start, span_end) in [("1e999", 0, 5), ("-1e309", 0, 6), ("a == 1e309", 5, 10)]
    {
        let error = lex_until_end_of_expression(input, ExpressionTermination::EndOfText)
            .error
            .unwrap();
        similar_asserts::assert_eq!(
            actual: (error.kind, error.span.start().to_usize(), error.span.end().to_usize()),
            expected: (SyntaxErrorKind::NumberOutsideTheDoubleRange, span_start, span_end),
            "{input}"
        );
    }
    for input in [
        "Infinity",
        "-Infinity",
        "99999999999",
        "1.7976931348623157e308",
    ] {
        let lexed = lex_until_end_of_expression(input, ExpressionTermination::EndOfText);
        similar_asserts::assert_eq!(actual: lexed.error, expected: None, "{input}");
    }
}

#[test]
fn numbers_the_runner_rejects_are_one_unrecognized_number_error() {
    for (input, span_start, span_end) in [
        ("-0xFF", 0, 5),
        ("1x", 0, 2),
        ("0o8", 0, 3),
        ("a == 1x", 5, 7),
        ("f(0o8, 1)", 2, 5),
        ("-infinity", 0, 9),
        ("-INFINITY", 0, 9),
        ("+infinity", 0, 9),
    ] {
        let error = lex_until_end_of_expression(input, ExpressionTermination::EndOfText)
            .error
            .unwrap();
        similar_asserts::assert_eq!(actual: error.kind, expected: SyntaxErrorKind::UnrecognizedNumber, "{input}");
        similar_asserts::assert_eq!(
            actual: (error.span.start().to_usize(), error.span.end().to_usize()),
            expected: (span_start, span_end),
            "{input}"
        );
    }
}

#[test]
fn go_test_lex_token_positions() {
    let text = "foo( true && 0.1234, github.issue )}}";
    let starts: Vec<_> = lex_like_go(text)
        .tokens
        .iter()
        .map(|token| token.span.start().to_usize())
        .collect();
    similar_asserts::assert_eq!(
        actual: starts,
        expected: [0, 3, 5, 10, 13, 19, 21, 27, 28, 34, 35],
        "{GO_LEXER_TESTS}"
    );
}

#[test]
fn the_error_span_of_a_character_that_starts_no_token_covers_that_character() {
    let error = lex_like_go("é == λ").error.unwrap();
    similar_asserts::assert_eq!(
        actual: error.kind,
        expected: SyntaxErrorKind::UnexpectedCharacterInExpression { found: 'é' }
    );
    similar_asserts::assert_eq!(
        actual: (error.span.start().to_usize(), error.span.end().to_usize()),
        expected: (0, 2)
    );
}

/// The runner reads `&`, `|` or `=` without its second character, and a `}`, with the text up to
/// the next token boundary as one unexpected token: `LexicalAnalyzer.cs`, `ReadOperator` and
/// `ReadKeywordToken`.
#[test]
fn an_incomplete_operator_is_an_error_from_its_first_character_to_the_next_token_boundary() {
    use SyntaxErrorKind::*;
    use UnexpectedInput::{Character, EndOfInput};
    let end_of_text = ExpressionTermination::EndOfText;
    let closing_braces = ExpressionTermination::ClosingBraces;
    let cases = [
        (
            "github.sha & github.ref",
            end_of_text,
            UnexpectedInputInAndOperator {
                found: Character(' '),
            },
            ("github.sha ", "&"),
        ),
        (
            "github.sha | github.ref",
            end_of_text,
            UnexpectedInputInOrOperator {
                found: Character(' '),
            },
            ("github.sha ", "|"),
        ),
        (
            "github.sha = github.ref",
            end_of_text,
            UnexpectedInputInEqualityOperator {
                found: Character(' '),
            },
            ("github.sha ", "="),
        ),
        (
            "a &b1.c",
            end_of_text,
            UnexpectedInputInAndOperator {
                found: Character('b'),
            },
            ("a ", "&b1"),
        ),
        (
            "1 == 2 &",
            end_of_text,
            UnexpectedInputInAndOperator { found: EndOfInput },
            ("1 == 2 ", "&"),
        ),
        (
            "a =b}}",
            closing_braces,
            UnexpectedInputInEqualityOperator {
                found: Character('b'),
            },
            ("a ", "=b"),
        ),
        (
            "github.sha }x }}",
            closing_braces,
            UnexpectedInputInClosingBraces {
                found: Character('x'),
            },
            ("github.sha ", "}x"),
        ),
    ];
    for (input, termination, kind, text_before_and_under_the_span) in cases {
        let error = lex_until_end_of_expression(input, termination)
            .error
            .unwrap();
        let (start, end) = (error.span.start().to_usize(), error.span.end().to_usize());
        similar_asserts::assert_eq!(
            actual: (error.kind, (&input[..start], &input[start..end])),
            expected: (kind, text_before_and_under_the_span),
            "{input}"
        );
    }
}

/// The runner reads a keyword up to the next token boundary, and a keyword that holds another
/// character than a letter, a digit, `_` or `-` is one unexpected token: `LexicalAnalyzer.cs`,
/// `ReadKeywordToken`.
#[test]
fn a_name_with_an_illegal_character_is_an_error_from_the_start_of_the_name() {
    use SyntaxErrorKind::*;
    let cases = [
        ("github.sha\0 == 1", NulCharacter, ("github.", "sha\0")),
        (
            "github.sha$x.y",
            IllegalCharacterInName { found: '$' },
            ("github.", "sha$x"),
        ),
        (
            "a == b*",
            IllegalCharacterInName { found: '*' },
            ("a == ", "b*"),
        ),
        (
            "nameé",
            IllegalCharacterInName { found: 'é' },
            ("", "nameé"),
        ),
    ];
    for (input, kind, text_before_and_under_the_span) in cases {
        let error = lex_until_end_of_expression(input, ExpressionTermination::EndOfText)
            .error
            .unwrap();
        let (start, end) = (error.span.start().to_usize(), error.span.end().to_usize());
        similar_asserts::assert_eq!(
            actual: (error.kind, (&input[..start], &input[start..end])),
            expected: (kind, text_before_and_under_the_span),
            "{input:?}"
        );
    }
}

#[test]
fn lexing_without_closing_braces_ends_at_the_end_of_text() {
    let text = concat!("a.b\r\n", "[ 'x' ]",);
    let lexed = lex_until_end_of_expression(text, ExpressionTermination::EndOfText);
    similar_asserts::assert_eq!(actual: lexed.error, expected: None);
    similar_asserts::assert_eq!(
        actual: token_texts(text, &lexed),
        expected: ["a", ".", "b", "[", "'x'", "]", ""]
    );
    let end = lexed.tokens.last().unwrap();
    similar_asserts::assert_eq!(actual: end.kind, expected: TokenKind::EndOfExpression);
    similar_asserts::assert_eq!(actual: end.span.start().to_usize(), expected: text.len());
}

#[test]
fn closing_braces_before_the_end_of_text_are_an_error() {
    let lexed = lex_until_end_of_expression("a }} b", ExpressionTermination::EndOfText);
    similar_asserts::assert_eq!(actual: token_texts("a }} b", &lexed), expected: ["a"]);
    let error = lexed.error.unwrap();
    similar_asserts::assert_eq!(actual: error.kind, expected: SyntaxErrorKind::ClosingBracesBeforeEndOfText);
    similar_asserts::assert_eq!(
        actual: (error.span.start().to_usize(), error.span.end().to_usize()),
        expected: (2, 6)
    );
}

#[test]
fn a_leading_byte_order_mark_is_skipped_like_go_text_scanner() {
    let text = "\u{feff}true";
    let lexed = lex_until_end_of_expression(text, ExpressionTermination::EndOfText);
    similar_asserts::assert_eq!(actual: lexed.error, expected: None);
    similar_asserts::assert_eq!(actual: lexed.tokens[0].span.start().to_usize(), expected: 3);
    similar_asserts::assert_eq!(actual: token_texts(text, &lexed), expected: ["true", ""]);
}

#[test]
fn a_nul_character_outside_a_name_is_reported_at_the_character() {
    for (input, span_start, span_end) in [("\0", 0, 1), ("a == \0", 5, 6), ("true }}\0", 7, 8)] {
        let error = lex_like_go(input).error.unwrap();
        similar_asserts::assert_eq!(
            actual: (error.kind, error.span.start().to_usize(), error.span.end().to_usize()),
            expected: (SyntaxErrorKind::NulCharacter, span_start, span_end),
            "{input:?}"
        );
    }
}

#[test]
fn a_nul_character_inside_a_string_literal_is_part_of_the_string() {
    let text = "a == 'b\0'";
    let lexed = lex_until_end_of_expression(text, ExpressionTermination::EndOfText);
    similar_asserts::assert_eq!(actual: lexed.error, expected: None);
    similar_asserts::assert_eq!(actual: token_texts(text, &lexed), expected: ["a", "==", "'b\0'", ""]);
}

#[test]
fn unicode_whitespace_separates_tokens_like_the_runner() {
    for whitespace in ['\u{00a0}', '\u{0085}', '\u{2003}', '\u{3000}', '\u{000b}'] {
        let text = format!("secrets.TOKEN{whitespace}&&{whitespace}true");
        let lexed = lex_until_end_of_expression(&text, ExpressionTermination::EndOfText);
        similar_asserts::assert_eq!(actual: lexed.error, expected: None, "{whitespace:?}");
        similar_asserts::assert_eq!(
            actual: lexed
                .tokens
                .iter()
                .map(|token| token.kind)
                .collect::<Vec<_>>(),
            expected: [
                TokenKind::Identifier,
                TokenKind::Dot,
                TokenKind::Identifier,
                TokenKind::And,
                TokenKind::Identifier,
                TokenKind::EndOfExpression,
            ]
        );
    }
    let zero_width_space =
        lex_until_end_of_expression("true &&\u{200b}true", ExpressionTermination::EndOfText);
    similar_asserts::assert_eq!(
        actual: zero_width_space.error.map(|error| error.kind),
        expected: Some(SyntaxErrorKind::UnexpectedCharacterInExpression { found: '\u{200b}' })
    );
}

#[test]
fn numbers_end_before_closing_braces_only_when_braces_terminate_the_expression() {
    let terminated = lex_until_end_of_expression("1}}", ExpressionTermination::ClosingBraces);
    similar_asserts::assert_eq!(actual: terminated.error, expected: None);
    similar_asserts::assert_eq!(
        actual: terminated
            .tokens
            .iter()
            .map(|token| token.kind)
            .collect::<Vec<_>>(),
        expected: [TokenKind::IntegerLiteral, TokenKind::EndOfExpression]
    );
    let whole_text = lex_until_end_of_expression("1}", ExpressionTermination::EndOfText);
    similar_asserts::assert_eq!(
        actual: whole_text.error.map(|error| error.kind),
        expected: Some(SyntaxErrorKind::UnrecognizedNumber)
    );
}
