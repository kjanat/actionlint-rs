use actionlint_source_text::Span;

use super::go_string_quoting::{quote_like_go_rune, quote_like_go_string, quote_list_like_go};
use crate::syntax_errors::{ExpectedCharacters, SyntaxError, SyntaxErrorKind, UnexpectedInput};
use crate::tokens::TokenKind;

pub(super) fn go_message(error: &SyntaxError, source: &str) -> String {
    let kind = &error.kind;
    match kind {
        SyntaxErrorKind::NulCharacter => {
            "scan error while lexing expression: invalid character NUL".to_owned()
        }
        SyntaxErrorKind::UnexpectedEndOfInput => {
            "unexpected EOF while lexing expression".to_owned()
        }
        SyntaxErrorKind::UnexpectedCharacterInExpression { found } => {
            lexing_message(kind, UnexpectedInput::Character(*found), "expression")
        }
        SyntaxErrorKind::UnexpectedInputInIntegerPart { found } => {
            lexing_message(kind, *found, "integer part of number")
        }
        SyntaxErrorKind::UnexpectedInputInFractionPart { found } => {
            lexing_message(kind, *found, "fraction part of float number")
        }
        SyntaxErrorKind::UnexpectedInputInExponentPart { found } => {
            lexing_message(kind, *found, "exponent part of float number")
        }
        SyntaxErrorKind::UnexpectedInputInHexadecimalInteger { found } => {
            lexing_message(kind, *found, "hex integer")
        }
        SyntaxErrorKind::UnexpectedCharacterAfterNumber { number_span, found } => lexing_message(
            kind,
            UnexpectedInput::Character(*found),
            &format!("character following number {}", slice(source, *number_span)),
        ),
        SyntaxErrorKind::UnexpectedCharacterAfterHexadecimalInteger { number_span, found } => {
            lexing_message(
                kind,
                UnexpectedInput::Character(*found),
                &format!(
                    "character following hex integer {}",
                    slice(source, *number_span)
                ),
            )
        }
        SyntaxErrorKind::UnterminatedStringLiteral => {
            lexing_message(kind, UnexpectedInput::EndOfInput, "end of string literal")
        }
        SyntaxErrorKind::UnexpectedInputInClosingBraces { found } => {
            lexing_message(kind, *found, "end marker }}")
        }
        SyntaxErrorKind::UnexpectedInputInEqualityOperator { found } => {
            lexing_message(kind, *found, "== operator")
        }
        SyntaxErrorKind::UnexpectedInputInAndOperator { found } => {
            lexing_message(kind, *found, "&& operator")
        }
        SyntaxErrorKind::UnexpectedInputInOrOperator { found } => {
            lexing_message(kind, *found, "|| operator")
        }
        SyntaxErrorKind::UnexpectedTokenInsteadOfOperand { found } => parsing_message(
            kind,
            *found,
            "variable access, function call, null, bool, int, float or string",
        ),
        SyntaxErrorKind::UnexpectedTokenAfterDot { found } => parsing_message(
            kind,
            *found,
            "object property dereference like 'a.b' or array element dereference like 'a.*'",
        ),
        SyntaxErrorKind::UnexpectedTokenInsteadOfClosingBracket { found } => {
            parsing_message(kind, *found, "closing bracket ']' for index access")
        }
        SyntaxErrorKind::UnexpectedTokenInsteadOfClosingParenthesis { found } => {
            parsing_message(kind, *found, "closing ')' of nested expression (...)")
        }
        SyntaxErrorKind::UnexpectedTokenInFunctionArguments { found } => {
            parsing_message(kind, *found, "arguments of function call")
        }
        SyntaxErrorKind::IntegerLiteralOutOfRange => {
            let quoted = quote_like_go_string(slice(source, error.span));
            format!(
                "parsing invalid integer literal {quoted}: strconv.ParseInt: parsing {quoted}: value out of range"
            )
        }
        SyntaxErrorKind::FloatLiteralOutOfRange => {
            let quoted = quote_like_go_string(slice(source, error.span));
            format!(
                "parsing invalid float literal {quoted}: strconv.ParseFloat: parsing {quoted}: value out of range"
            )
        }
        SyntaxErrorKind::TokensAfterExpression { remaining } => format!(
            "parser did not reach end of input after parsing the expression. {} remaining token(s) in the input: {}",
            remaining.len(),
            quote_list_like_go(remaining.iter().copied().map(go_token_name))
        ),
        SyntaxErrorKind::ExpressionDepthExceedsRunnerLimit { limit } => {
            format!("exceeded max expression depth {limit}")
        }
        SyntaxErrorKind::NestingDepthExceedsParserLimit { limit } => {
            format!("expression nesting exceeds parser limit of {limit}")
        }
        SyntaxErrorKind::ClosingBracesBeforeEndOfText => {
            "unexpected end marker }} before the end of the expression text".to_owned()
        }
    }
}

fn slice(source: &str, span: Span) -> &str {
    source
        .get(span.start().to_usize()..span.end().to_usize())
        .unwrap_or_default()
}

fn lexing_message(kind: &SyntaxErrorKind, found: UnexpectedInput, while_lexing: &str) -> String {
    let (description, note) = match found {
        UnexpectedInput::EndOfInput => ("EOF".to_owned(), ""),
        UnexpectedInput::Character(character) => (
            format!("character {}", quote_like_go_rune(character)),
            if character == '"' {
                ". do you mean string literals? only single quotes are available for string delimiter"
            } else {
                ""
            },
        ),
    };
    let expected = kind
        .expected_characters()
        .map_or("", go_expected_characters);
    format!("got unexpected {description} while lexing {while_lexing}, expecting {expected}{note}")
}

fn go_expected_characters(expected: ExpectedCharacters) -> &'static str {
    match expected {
        ExpectedCharacters::ExpressionStart => {
            "'a'..'z', 'A'..'Z', '_', '0'..'9', ''', '}', '(', ')', '[', ']', '.', '!', '<', '>', '=', '&', '|', '*', ',', ' '"
        }
        ExpectedCharacters::DecimalDigit => "'0'..'9'",
        ExpectedCharacters::HexadecimalDigit => "'0'..'9', 'a'..'f', 'A'..'F'",
        ExpectedCharacters::DelimiterAfterNumber => {
            "''', '}', '(', ')', '[', ']', '.', '!', '<', '>', '=', '&', '|', '*', ',', ' '"
        }
        ExpectedCharacters::SingleQuote => "'''",
        ExpectedCharacters::ClosingBrace => "'}'",
        ExpectedCharacters::EqualsSign => "'='",
        ExpectedCharacters::Ampersand => "'&'",
        ExpectedCharacters::VerticalBar => "'|'",
    }
}

fn parsing_message(kind: &SyntaxErrorKind, found: TokenKind, while_parsing: &str) -> String {
    let description = if found == TokenKind::EndOfExpression {
        "end of input".to_owned()
    } else {
        format!("token {}", quote_like_go_string(go_token_name(found)))
    };
    format!(
        "unexpected {description} while parsing {while_parsing}. expecting {}",
        quote_list_like_go(
            kind.expected_token_kinds()
                .iter()
                .copied()
                .map(go_token_name)
        )
    )
}

pub(super) fn go_token_name(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::EndOfExpression => "END",
        TokenKind::Identifier => "IDENT",
        TokenKind::StringLiteral => "STRING",
        TokenKind::IntegerLiteral => "INTEGER",
        TokenKind::FloatLiteral => "FLOAT",
        TokenKind::LeftParenthesis => "(",
        TokenKind::RightParenthesis => ")",
        TokenKind::LeftBracket => "[",
        TokenKind::RightBracket => "]",
        TokenKind::Dot => ".",
        TokenKind::Not => "!",
        TokenKind::Less => "<",
        TokenKind::LessOrEqual => "<=",
        TokenKind::Greater => ">",
        TokenKind::GreaterOrEqual => ">=",
        TokenKind::Equal => "==",
        TokenKind::NotEqual => "!=",
        TokenKind::And => "&&",
        TokenKind::Or => "||",
        TokenKind::Star => "*",
        TokenKind::Comma => ",",
    }
}
