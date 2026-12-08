use actionlint_source_text::{ByteOffset, Span};

use super::go_messages::{go_message, go_token_name};
use crate::syntax_errors::{SyntaxError, SyntaxErrorKind, UnexpectedInput};
use crate::tokens::TokenKind;

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

#[test]
fn every_error_kind_has_the_go_message() {
    use SyntaxErrorKind::*;
    use TokenKind::{EndOfExpression, Identifier};
    let character = UnexpectedInput::Character('x');
    let end = UnexpectedInput::EndOfInput;
    let source = "12x 0x1z 2147483648 1e999";
    let cases = [
        (
            NulCharacter,
            span(0, 0),
            "scan error while lexing expression: invalid character NUL",
        ),
        (
            UnexpectedEndOfInput,
            span(0, 0),
            "unexpected EOF while lexing expression",
        ),
        (
            UnexpectedCharacterInExpression { found: '?' },
            span(0, 0),
            "got unexpected character '?' while lexing expression, expecting 'a'..'z', 'A'..'Z', '_', '0'..'9', ''', '}', '(', ')', '[', ']', '.', '!', '<', '>', '=', '&', '|', '*', ',', ' '",
        ),
        (
            UnexpectedInputInIntegerPart { found: end },
            span(0, 0),
            "got unexpected EOF while lexing integer part of number, expecting '0'..'9'",
        ),
        (
            UnexpectedInputInFractionPart { found: character },
            span(0, 0),
            "got unexpected character 'x' while lexing fraction part of float number, expecting '0'..'9'",
        ),
        (
            UnexpectedInputInExponentPart { found: character },
            span(0, 0),
            "got unexpected character 'x' while lexing exponent part of float number, expecting '0'..'9'",
        ),
        (
            UnexpectedInputInHexadecimalInteger { found: end },
            span(0, 0),
            "got unexpected EOF while lexing hex integer, expecting '0'..'9', 'a'..'f', 'A'..'F'",
        ),
        (
            UnexpectedCharacterAfterNumber {
                number_span: span(0, 2),
                found: 'x',
            },
            span(2, 3),
            "got unexpected character 'x' while lexing character following number 12, expecting ''', '}', '(', ')', '[', ']', '.', '!', '<', '>', '=', '&', '|', '*', ',', ' '",
        ),
        (
            UnexpectedCharacterAfterHexadecimalInteger {
                number_span: span(4, 7),
                found: 'z',
            },
            span(7, 8),
            "got unexpected character 'z' while lexing character following hex integer 0x1, expecting ''', '}', '(', ')', '[', ']', '.', '!', '<', '>', '=', '&', '|', '*', ',', ' '",
        ),
        (
            UnterminatedStringLiteral,
            span(0, 0),
            "got unexpected EOF while lexing end of string literal, expecting '''",
        ),
        (
            UnexpectedInputInClosingBraces { found: character },
            span(0, 0),
            "got unexpected character 'x' while lexing end marker }}, expecting '}'",
        ),
        (
            UnexpectedInputInEqualityOperator {
                found: UnexpectedInput::Character('"'),
            },
            span(0, 0),
            "got unexpected character '\"' while lexing == operator, expecting '='. do you mean string literals? only single quotes are available for string delimiter",
        ),
        (
            UnexpectedInputInAndOperator { found: end },
            span(0, 0),
            "got unexpected EOF while lexing && operator, expecting '&'",
        ),
        (
            UnexpectedInputInOrOperator {
                found: UnexpectedInput::Character('\''),
            },
            span(0, 0),
            "got unexpected character '\\'' while lexing || operator, expecting '|'",
        ),
        (
            UnexpectedTokenInsteadOfOperand {
                found: EndOfExpression,
            },
            span(0, 0),
            "unexpected end of input while parsing variable access, function call, null, bool, int, float or string. expecting \"IDENT\", \"(\", \"INTEGER\", \"FLOAT\", \"STRING\"",
        ),
        (
            UnexpectedTokenAfterDot {
                found: TokenKind::IntegerLiteral,
            },
            span(0, 0),
            "unexpected token \"INTEGER\" while parsing object property dereference like 'a.b' or array element dereference like 'a.*'. expecting \"IDENT\", \"*\"",
        ),
        (
            UnexpectedTokenInsteadOfClosingBracket {
                found: TokenKind::RightParenthesis,
            },
            span(0, 0),
            "unexpected token \")\" while parsing closing bracket ']' for index access. expecting \"]\"",
        ),
        (
            UnexpectedTokenInsteadOfClosingParenthesis {
                found: TokenKind::RightBracket,
            },
            span(0, 0),
            "unexpected token \"]\" while parsing closing ')' of nested expression (...). expecting \")\"",
        ),
        (
            UnexpectedTokenInFunctionArguments {
                found: TokenKind::StringLiteral,
            },
            span(0, 0),
            "unexpected token \"STRING\" while parsing arguments of function call. expecting \",\", \")\"",
        ),
        (
            IntegerLiteralOutOfRange,
            span(9, 19),
            "parsing invalid integer literal \"2147483648\": strconv.ParseInt: parsing \"2147483648\": value out of range",
        ),
        (
            FloatLiteralOutOfRange,
            span(20, 25),
            "parsing invalid float literal \"1e999\": strconv.ParseFloat: parsing \"1e999\": value out of range",
        ),
        (
            TokensAfterExpression {
                remaining: vec![Identifier, TokenKind::Comma],
            },
            span(0, 0),
            "parser did not reach end of input after parsing the expression. 2 remaining token(s) in the input: \"IDENT\", \",\"",
        ),
        (
            ExpressionDepthExceedsRunnerLimit { limit: 50 },
            span(0, 0),
            "exceeded max expression depth 50",
        ),
        (
            NestingDepthExceedsParserLimit { limit: 128 },
            span(0, 0),
            "expression nesting exceeds parser limit of 128",
        ),
        (
            ClosingBracesBeforeEndOfText,
            span(0, 0),
            "unexpected end marker }} before the end of the expression text",
        ),
    ];
    for (kind, error_span, message) in cases {
        let error = SyntaxError {
            kind,
            span: error_span,
        };
        assert_eq!(go_message(&error, source), message);
    }
}

#[test]
fn every_token_kind_has_the_go_name() {
    use TokenKind::*;
    let names: Vec<_> = [
        EndOfExpression,
        Identifier,
        StringLiteral,
        IntegerLiteral,
        FloatLiteral,
        LeftParenthesis,
        RightParenthesis,
        LeftBracket,
        RightBracket,
        Dot,
        Not,
        Less,
        LessOrEqual,
        Greater,
        GreaterOrEqual,
        Equal,
        NotEqual,
        And,
        Or,
        Star,
        Comma,
    ]
    .into_iter()
    .map(go_token_name)
    .collect();
    assert_eq!(
        names,
        [
            "END", "IDENT", "STRING", "INTEGER", "FLOAT", "(", ")", "[", "]", ".", "!", "<", "<=",
            ">", ">=", "==", "!=", "&&", "||", "*", ","
        ]
    );
}
