use actionlint_source_text::Span;

use crate::tokens::TokenKind;

pub const RUNNER_EXPRESSION_DEPTH_LIMIT: usize = 50;
pub const PARSER_NESTING_DEPTH_LIMIT: usize = 128;

/// The runner rejects an expression longer than this many UTF-16 code units.
///
/// - the check: [`ExpressionParser.cs`, line 443][expression-length-check]
/// - the limit: [`ExpressionConstants.cs`, line 32][expression-length-limit]
///
/// [expression-length-check]: https://github.com/actions/runner/blob/4f3a1023d8715cf4e18d94a16429ba99901182ac/src/Sdk/Expressions/ExpressionParser.cs#L443
/// [expression-length-limit]: https://github.com/actions/runner/blob/4f3a1023d8715cf4e18d94a16429ba99901182ac/src/Sdk/Expressions/ExpressionConstants.cs#L32
pub const RUNNER_EXPRESSION_LENGTH_LIMIT: usize = 21000;

/// The length that the runner compares with [`RUNNER_EXPRESSION_LENGTH_LIMIT`]: the UTF-16 code
/// units of the expression without its surrounding whitespace.
pub fn runner_expression_length(expression_text: &str) -> usize {
    expression_text.trim().encode_utf16().count()
}

/// The position that GitHub names in a parse error: the UTF-16 code unit at `offset` in the
/// expression without its surrounding whitespace, counted from 1.
///
/// - trimming the expression: [`TemplateReader.cs`, line 637][expression-trim]
/// - the position: [`ParseException.cs`, line 57][parse-exception-position]
///
/// [expression-trim]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L637
/// [parse-exception-position]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Sdk/DTExpressions2/Expressions2/ParseException.cs#L57
pub fn runner_position_in_expression(expression_text: &str, offset: usize) -> usize {
    let start = expression_text.len() - expression_text.trim_start().len();
    let end = start + expression_text.trim().len();
    let before = expression_text
        .get(start..offset.clamp(start, end))
        .unwrap_or_default();
    before.encode_utf16().count() + 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnexpectedInput {
    Character(char),
    EndOfInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExpectedCharacters {
    ExpressionStart,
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
    IllegalCharacterInName { found: char },
    UnrecognizedNumber,
    NumberOutsideTheDoubleRange,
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
            Self::UnterminatedStringLiteral => Some(ExpectedCharacters::SingleQuote),
            Self::UnexpectedInputInClosingBraces { .. } => Some(ExpectedCharacters::ClosingBrace),
            Self::UnexpectedInputInEqualityOperator { .. } => Some(ExpectedCharacters::EqualsSign),
            Self::UnexpectedInputInAndOperator { .. } => Some(ExpectedCharacters::Ampersand),
            Self::UnexpectedInputInOrOperator { .. } => Some(ExpectedCharacters::VerticalBar),
            Self::NulCharacter
            | Self::UnexpectedEndOfInput
            | Self::IllegalCharacterInName { .. }
            | Self::UnrecognizedNumber
            | Self::NumberOutsideTheDoubleRange
            | Self::UnexpectedTokenInsteadOfOperand { .. }
            | Self::UnexpectedTokenAfterDot { .. }
            | Self::UnexpectedTokenInsteadOfClosingBracket { .. }
            | Self::UnexpectedTokenInsteadOfClosingParenthesis { .. }
            | Self::UnexpectedTokenInFunctionArguments { .. }
            | Self::TokensAfterExpression { .. }
            | Self::ExpressionDepthExceedsRunnerLimit { .. }
            | Self::NestingDepthExceedsParserLimit { .. }
            | Self::ClosingBracesBeforeEndOfText => None,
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
            Self::NulCharacter
            | Self::UnexpectedEndOfInput
            | Self::UnexpectedCharacterInExpression { .. }
            | Self::IllegalCharacterInName { .. }
            | Self::UnrecognizedNumber
            | Self::NumberOutsideTheDoubleRange
            | Self::UnterminatedStringLiteral
            | Self::UnexpectedInputInClosingBraces { .. }
            | Self::UnexpectedInputInEqualityOperator { .. }
            | Self::UnexpectedInputInAndOperator { .. }
            | Self::UnexpectedInputInOrOperator { .. }
            | Self::ExpressionDepthExceedsRunnerLimit { .. }
            | Self::NestingDepthExceedsParserLimit { .. }
            | Self::ClosingBracesBeforeEndOfText => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SyntaxError {
    pub kind: SyntaxErrorKind,
    pub span: Span,
}
