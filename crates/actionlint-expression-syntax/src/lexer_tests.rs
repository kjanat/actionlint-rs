use actionlint_source_text::{ByteOffset, Span};

use crate::lexer::{ExpressionTermination, lex_expression, lex_until_end_of_expression};
use crate::syntax_errors::{SyntaxErrorKind, UnexpectedInput};
use crate::tokens::TokenKind;

const GO_LEXER_TESTS: &str = "internal/languages/expressions/syntax/expr_lexer_test.go";

fn lex_like_go(text: &str) -> crate::lexer::LexedExpression {
    lex_until_end_of_expression(text, ExpressionTermination::ClosingBraces)
}

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

fn token_texts<'text>(text: &'text str, lexed: &crate::lexer::LexedExpression) -> Vec<&'text str> {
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
        ("hex int", "0x1e", IntegerLiteral),
        ("hex int part2", "0xf", IntegerLiteral),
        ("hex int with upper case", "0x1E", IntegerLiteral),
        ("hex int part3", "0xa", IntegerLiteral),
        ("negative hex int", "-0x1e", IntegerLiteral),
        ("hex zero", "0x0", IntegerLiteral),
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
        ("dot operator", ".", Dot),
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
        assert_eq!(lexed.error, None, "{GO_LEXER_TESTS}: {what}");
        let kinds: Vec<_> = lexed.tokens.iter().map(|token| token.kind).collect();
        assert_eq!(kinds, [kind, EndOfExpression], "{GO_LEXER_TESTS}: {what}");
        assert_eq!(
            token_texts(&text, &lexed),
            [input, "}}"],
            "{GO_LEXER_TESTS}: {what}"
        );
        assert_eq!(
            lexed.tokens[1].span.end().to_usize(),
            text.len(),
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
        assert_eq!(lexed.error, None, "{GO_LEXER_TESTS}: {what}");
        let mut expected_kinds = kinds.to_vec();
        expected_kinds.push(EndOfExpression);
        let mut expected_values = values.to_vec();
        expected_values.push("}}");
        let lexed_kinds: Vec<_> = lexed.tokens.iter().map(|token| token.kind).collect();
        assert_eq!(lexed_kinds, expected_kinds, "{GO_LEXER_TESTS}: {what}");
        assert_eq!(
            token_texts(&text, &lexed),
            expected_values,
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
            1,
        ),
        ("unexpected EOF", "42", UnexpectedEndOfInput, 3),
        ("empty string", "", UnexpectedEndOfInput, 1),
        (
            "broken string literal",
            "'foo bar",
            UnterminatedStringLiteral,
            9,
        ),
        (
            "broken string literal with escape",
            "'foo bar''",
            UnterminatedStringLiteral,
            11,
        ),
        (
            "invalid char after -",
            "-a",
            UnexpectedInputInIntegerPart {
                found: Character('a'),
            },
            2,
        ),
        (
            "EOF after -",
            "-",
            UnexpectedInputInIntegerPart { found: EndOfInput },
            2,
        ),
        (
            "invalid char after 0",
            "0d",
            UnexpectedCharacterAfterNumber {
                number_span: span(0, 1),
                found: 'd',
            },
            2,
        ),
        (
            "invalid char after number",
            "123d",
            UnexpectedCharacterAfterNumber {
                number_span: span(0, 3),
                found: 'd',
            },
            4,
        ),
        (
            "invalid char in fraction part of float",
            "1.e1",
            UnexpectedInputInFractionPart {
                found: Character('e'),
            },
            3,
        ),
        (
            "invalid char in exponent part of float",
            "1.0e_",
            UnexpectedInputInExponentPart {
                found: Character('_'),
            },
            5,
        ),
        (
            "no number after - in exponent part",
            "1.0e-",
            UnexpectedInputInExponentPart { found: EndOfInput },
            6,
        ),
        (
            "no number after + in exponent part",
            "1.0e+",
            UnexpectedInputInExponentPart { found: EndOfInput },
            6,
        ),
        (
            "invalid char in exponent part after +",
            "1.0e+_",
            UnexpectedInputInExponentPart {
                found: Character('_'),
            },
            6,
        ),
        (
            "invalid char in hex int",
            "0xg",
            UnexpectedInputInHexadecimalInteger {
                found: Character('g'),
            },
            3,
        ),
        (
            "unexpected EOF after 0x",
            "0x",
            UnexpectedInputInHexadecimalInteger { found: EndOfInput },
            3,
        ),
        (
            "invalid char at end of input",
            "'in {string} it {{is}} ok'}_",
            UnexpectedInputInClosingBraces {
                found: Character('_'),
            },
            28,
        ),
        (
            "invalid char after =",
            "=3",
            UnexpectedInputInEqualityOperator {
                found: Character('3'),
            },
            2,
        ),
        (
            "invalid char after &",
            "&3",
            UnexpectedInputInAndOperator {
                found: Character('3'),
            },
            2,
        ),
        (
            "invalid char after |",
            "|3",
            UnexpectedInputInOrOperator {
                found: Character('3'),
            },
            2,
        ),
        (
            "unexpected EOF while lexing int",
            "0x",
            UnexpectedInputInHexadecimalInteger { found: EndOfInput },
            3,
        ),
        (
            "unexpected EOF while lexing fraction of float",
            "0.",
            UnexpectedInputInFractionPart { found: EndOfInput },
            3,
        ),
        (
            "unexpected EOF while lexing exponent of float",
            "0.1e",
            UnexpectedInputInExponentPart { found: EndOfInput },
            5,
        ),
        (
            "unexpected EOF while lexing end marker",
            "}",
            UnexpectedInputInClosingBraces { found: EndOfInput },
            2,
        ),
        (
            "unexpected EOF while lexing == operator",
            "=",
            UnexpectedInputInEqualityOperator { found: EndOfInput },
            2,
        ),
        (
            "unexpected EOF while lexing && operator",
            "&",
            UnexpectedInputInAndOperator { found: EndOfInput },
            2,
        ),
        (
            "unexpected EOF while lexing || operator",
            "|",
            UnexpectedInputInOrOperator { found: EndOfInput },
            2,
        ),
        ("empty string", "", UnexpectedEndOfInput, 1),
        (
            "special note for string literals with double quotes",
            "\"hello\"",
            UnexpectedCharacterInExpression { found: '"' },
            1,
        ),
        (
            "integer starts with zero",
            "0123",
            UnexpectedCharacterAfterNumber {
                number_span: span(0, 1),
                found: '1',
            },
            2,
        ),
        (
            "hex integer starts with zero",
            "0x0123",
            UnexpectedCharacterAfterHexadecimalInteger {
                number_span: span(0, 3),
                found: '1',
            },
            4,
        ),
        (
            "hex integer starts with zero and followed by e",
            "0x0e1",
            UnexpectedCharacterAfterHexadecimalInteger {
                number_span: span(0, 3),
                found: 'e',
            },
            4,
        ),
        (
            "integer part lacks in float number",
            "-.0",
            UnexpectedInputInIntegerPart {
                found: Character('.'),
            },
            2,
        ),
        (
            "fraction part lacks in float number",
            "0.e1",
            UnexpectedInputInFractionPart {
                found: Character('e'),
            },
            3,
        ),
        (
            "invalid char after hex number",
            "0x1fz",
            UnexpectedCharacterAfterHexadecimalInteger {
                number_span: span(0, 4),
                found: 'z',
            },
            5,
        ),
    ];
    for (what, input, kind, one_based_column) in cases {
        let Some(error) = lex_like_go(input).error else {
            panic!("{GO_LEXER_TESTS}: {what}: no error");
        };
        assert_eq!(error.kind, kind, "{GO_LEXER_TESTS}: {what}");
        assert_eq!(
            error.span.start().to_usize() + 1,
            one_based_column,
            "{GO_LEXER_TESTS}: {what}"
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
    assert_eq!(
        starts,
        [0, 3, 5, 10, 13, 19, 21, 27, 28, 34, 35],
        "{GO_LEXER_TESTS}"
    );
}

#[test]
fn error_spans_cover_the_offending_character_or_are_empty_at_the_end() {
    let error = lex_like_go("é == λ").error.unwrap();
    assert_eq!(
        error.kind,
        SyntaxErrorKind::UnexpectedCharacterInExpression { found: 'é' }
    );
    assert_eq!(
        (error.span.start().to_usize(), error.span.end().to_usize()),
        (0, 2)
    );
    let error = lex_like_go("1 == 2 &").error.unwrap();
    assert_eq!(
        error.kind,
        SyntaxErrorKind::UnexpectedInputInAndOperator {
            found: UnexpectedInput::EndOfInput
        }
    );
    assert!(error.span.is_empty());
    assert_eq!(error.span.start().to_usize(), 8);
}

#[test]
fn lexing_without_closing_braces_ends_at_the_end_of_text() {
    let text = "a.b\r\n[ 'x' ]";
    let lexed = lex_expression(text);
    assert_eq!(lexed.error, None);
    assert_eq!(
        token_texts(text, &lexed),
        ["a", ".", "b", "[", "'x'", "]", ""]
    );
    let end = lexed.tokens.last().unwrap();
    assert_eq!(end.kind, TokenKind::EndOfExpression);
    assert_eq!(end.span.start().to_usize(), text.len());
}

#[test]
fn closing_braces_before_the_end_of_text_are_an_error() {
    let lexed = lex_expression("a }} b");
    assert_eq!(token_texts("a }} b", &lexed), ["a"]);
    let error = lexed.error.unwrap();
    assert_eq!(error.kind, SyntaxErrorKind::ClosingBracesBeforeEndOfText);
    assert_eq!(
        (error.span.start().to_usize(), error.span.end().to_usize()),
        (2, 6)
    );
}

#[test]
fn a_leading_byte_order_mark_is_skipped_like_go_text_scanner() {
    let text = "\u{feff}true";
    let lexed = lex_expression(text);
    assert_eq!(lexed.error, None);
    assert_eq!(lexed.tokens[0].span.start().to_usize(), 3);
    assert_eq!(token_texts(text, &lexed), ["true", ""]);
}

#[test]
fn a_nul_character_is_reported_once_the_scanner_looks_ahead_at_it() {
    let error = lex_like_go("\0").error.unwrap();
    assert_eq!(error.kind, SyntaxErrorKind::NulCharacter);
    assert_eq!(
        (error.span.start().to_usize(), error.span.end().to_usize()),
        (0, 1)
    );
    let error = lex_like_go("true }}\0").error.unwrap();
    assert_eq!(error.kind, SyntaxErrorKind::NulCharacter);
    assert_eq!(error.span.start().to_usize(), 7);
}
