use actionlint_source_text::Span;

use crate::syntax::tokens::TokenKind;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnexpectedInput {
    Character(char),
    EndOfInput,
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SyntaxError {
    pub kind: SyntaxErrorKind,
    pub span: Span,
}
