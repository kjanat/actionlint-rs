use actionlint_source_text::Span;

use crate::tokens::TokenKind;

pub const RUNNER_EXPRESSION_DEPTH_LIMIT: usize = 50;
pub const PARSER_NESTING_DEPTH_LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnexpectedInput {
    Character(char),
    EndOfInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExpectedCharacters {
    ExpressionStart,
    DecimalDigit,
    HexadecimalDigit,
    DelimiterAfterNumber,
    SingleQuote,
    ClosingBrace,
    EqualsSign,
    Ampersand,
    VerticalBar,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SyntaxErrorKind {
    NulCharacter,
    UnexpectedEndOfInput,
    UnexpectedCharacterInExpression { found: char },
    UnexpectedInputInIntegerPart { found: UnexpectedInput },
    UnexpectedInputInFractionPart { found: UnexpectedInput },
    UnexpectedInputInExponentPart { found: UnexpectedInput },
    UnexpectedInputInHexadecimalInteger { found: UnexpectedInput },
    UnexpectedCharacterAfterNumber { number_span: Span, found: char },
    UnexpectedCharacterAfterHexadecimalInteger { number_span: Span, found: char },
    UnterminatedStringLiteral,
    UnexpectedInputInClosingBraces { found: UnexpectedInput },
    UnexpectedInputInEqualityOperator { found: UnexpectedInput },
    UnexpectedInputInAndOperator { found: UnexpectedInput },
    UnexpectedInputInOrOperator { found: UnexpectedInput },
    UnexpectedTokenInsteadOfOperand { found: TokenKind },
    UnexpectedTokenAfterDot { found: TokenKind },
    UnexpectedTokenInsteadOfClosingBracket { found: TokenKind },
    UnexpectedTokenInsteadOfClosingParenthesis { found: TokenKind },
    UnexpectedTokenInFunctionArguments { found: TokenKind },
    IntegerLiteralOutOfRange,
    FloatLiteralOutOfRange,
    TokensAfterExpression { remaining: Vec<TokenKind> },
    ExpressionDepthExceedsRunnerLimit { limit: usize },
    NestingDepthExceedsParserLimit { limit: usize },
    ClosingBracesBeforeEndOfText,
}

impl SyntaxErrorKind {
    pub fn expected_characters(&self) -> Option<ExpectedCharacters> {
        match self {
            Self::UnexpectedCharacterInExpression { .. } => {
                Some(ExpectedCharacters::ExpressionStart)
            }
            Self::UnexpectedInputInIntegerPart { .. }
            | Self::UnexpectedInputInFractionPart { .. }
            | Self::UnexpectedInputInExponentPart { .. } => Some(ExpectedCharacters::DecimalDigit),
            Self::UnexpectedInputInHexadecimalInteger { .. } => {
                Some(ExpectedCharacters::HexadecimalDigit)
            }
            Self::UnexpectedCharacterAfterNumber { .. }
            | Self::UnexpectedCharacterAfterHexadecimalInteger { .. } => {
                Some(ExpectedCharacters::DelimiterAfterNumber)
            }
            Self::UnterminatedStringLiteral => Some(ExpectedCharacters::SingleQuote),
            Self::UnexpectedInputInClosingBraces { .. } => Some(ExpectedCharacters::ClosingBrace),
            Self::UnexpectedInputInEqualityOperator { .. } => Some(ExpectedCharacters::EqualsSign),
            Self::UnexpectedInputInAndOperator { .. } => Some(ExpectedCharacters::Ampersand),
            Self::UnexpectedInputInOrOperator { .. } => Some(ExpectedCharacters::VerticalBar),
            _ => None,
        }
    }

    pub fn expected_token_kinds(&self) -> &'static [TokenKind] {
        match self {
            Self::UnexpectedTokenInsteadOfOperand { .. } => &[
                TokenKind::Identifier,
                TokenKind::LeftParenthesis,
                TokenKind::IntegerLiteral,
                TokenKind::FloatLiteral,
                TokenKind::StringLiteral,
            ],
            Self::UnexpectedTokenAfterDot { .. } => &[TokenKind::Identifier, TokenKind::Star],
            Self::UnexpectedTokenInsteadOfClosingBracket { .. } => &[TokenKind::RightBracket],
            Self::UnexpectedTokenInsteadOfClosingParenthesis { .. } => {
                &[TokenKind::RightParenthesis]
            }
            Self::UnexpectedTokenInFunctionArguments { .. } => {
                &[TokenKind::Comma, TokenKind::RightParenthesis]
            }
            Self::TokensAfterExpression { .. } => &[TokenKind::EndOfExpression],
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SyntaxError {
    pub kind: SyntaxErrorKind,
    pub span: Span,
}
