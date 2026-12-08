use actionlint_diagnostic::Severity;
use actionlint_expression_syntax::{SyntaxError, SyntaxErrorKind, TokenKind, UnexpectedInput};
use actionlint_rule_api::{Expression, Reporter, Rule, RuleCode, RuleContext, RuleMetadata};
use actionlint_semantic_facts::ExpressionOccurrence;

use crate::expression_rule_support::{character_name, source_span};

pub struct ExpressionSyntax;

pub const INVALID_EXPRESSION_SYNTAX: RuleCode = RuleCode {
    name: "invalid-syntax",
    default_severity: Severity::Error,
};

impl Rule for ExpressionSyntax {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "expression-syntax",
        description: "Report expressions that the runner cannot parse",
        codes: &[&INVALID_EXPRESSION_SYNTAX],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for error in &subject.expression.syntax_errors {
            report.report(
                &INVALID_EXPRESSION_SYNTAX,
                source_span(subject.expression, error.span),
                syntax_error_message(error),
            );
        }
    }
}

fn input_name(input: UnexpectedInput) -> String {
    match input {
        UnexpectedInput::Character(character) => character_name(character),
        UnexpectedInput::EndOfInput => "the end of the expression".to_owned(),
    }
}

fn token_name(token: TokenKind) -> &'static str {
    match token {
        TokenKind::EndOfExpression => "the end of the expression",
        TokenKind::Identifier => "a name",
        TokenKind::StringLiteral => "a string",
        TokenKind::IntegerLiteral | TokenKind::FloatLiteral => "a number",
        TokenKind::LeftParenthesis => "\"(\"",
        TokenKind::RightParenthesis => "\")\"",
        TokenKind::LeftBracket => "\"[\"",
        TokenKind::RightBracket => "\"]\"",
        TokenKind::Dot => "\".\"",
        TokenKind::Not => "\"!\"",
        TokenKind::Less => "\"<\"",
        TokenKind::LessOrEqual => "\"<=\"",
        TokenKind::Greater => "\">\"",
        TokenKind::GreaterOrEqual => "\">=\"",
        TokenKind::Equal => "\"==\"",
        TokenKind::NotEqual => "\"!=\"",
        TokenKind::And => "\"&&\"",
        TokenKind::Or => "\"||\"",
        TokenKind::Star => "\"*\"",
        TokenKind::Comma => "\",\"",
    }
}

fn syntax_error_message(error: &SyntaxError) -> String {
    match &error.kind {
        SyntaxErrorKind::NulCharacter => "the expression contains U+0000".to_owned(),
        SyntaxErrorKind::UnexpectedEndOfInput => "the expression ends too early".to_owned(),
        SyntaxErrorKind::UnexpectedCharacterInExpression { found } => format!(
            "the character {} cannot start a token of an expression",
            character_name(*found)
        ),
        SyntaxErrorKind::UnrecognizedNumber => "the runner cannot read this as a number".to_owned(),
        SyntaxErrorKind::UnterminatedStringLiteral => {
            "the string has no closing single quote".to_owned()
        }
        SyntaxErrorKind::UnexpectedInputInClosingBraces { found } => format!(
            "\"}}}}\" closes an expression, found {} after \"}}\"",
            input_name(*found)
        ),
        SyntaxErrorKind::UnexpectedInputInEqualityOperator { found } => format!(
            "\"=\" must be followed by \"=\", found {}",
            input_name(*found)
        ),
        SyntaxErrorKind::UnexpectedInputInAndOperator { found } => format!(
            "\"&\" must be followed by \"&\", found {}",
            input_name(*found)
        ),
        SyntaxErrorKind::UnexpectedInputInOrOperator { found } => format!(
            "\"|\" must be followed by \"|\", found {}",
            input_name(*found)
        ),
        SyntaxErrorKind::UnexpectedTokenInsteadOfOperand { found } => {
            format!("a value is missing here, found {}", token_name(*found))
        }
        SyntaxErrorKind::UnexpectedTokenAfterDot { found } => format!(
            "\".\" must be followed by a property name or \"*\", found {}",
            token_name(*found)
        ),
        SyntaxErrorKind::UnexpectedTokenInsteadOfClosingBracket { found } => {
            format!("\"]\" is missing here, found {}", token_name(*found))
        }
        SyntaxErrorKind::UnexpectedTokenInsteadOfClosingParenthesis { found } => {
            format!("\")\" is missing here, found {}", token_name(*found))
        }
        SyntaxErrorKind::UnexpectedTokenInFunctionArguments { found } => format!(
            "function arguments continue with \",\" or end with \")\", found {}",
            token_name(*found)
        ),
        SyntaxErrorKind::TokensAfterExpression { remaining } => format!(
            "the expression is complete before {}",
            remaining
                .first()
                .map_or("the end of the expression", |token| token_name(*token))
        ),
        SyntaxErrorKind::ExpressionDepthExceedsRunnerLimit { limit } => {
            format!("the expression nests deeper than the runner limit of {limit}")
        }
        SyntaxErrorKind::NestingDepthExceedsParserLimit { limit } => {
            format!("the expression nests deeper than {limit} levels")
        }
        SyntaxErrorKind::ClosingBracesBeforeEndOfText => {
            "\"}}\" ends the expression before the end of the text".to_owned()
        }
    }
}
