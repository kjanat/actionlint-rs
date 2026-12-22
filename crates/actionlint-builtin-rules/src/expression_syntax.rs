use actionlint_diagnostic::{DiagnosticWording, GithubRejection, Severity};
use actionlint_expression_syntax::{
    RUNNER_EXPRESSION_LENGTH_LIMIT, SyntaxError, SyntaxErrorKind, TokenKind, UnexpectedInput,
    runner_expression_length,
};
use actionlint_rule_api::{Expression, Reporter, Rule, RuleCode, RuleContext, RuleMetadata};
use actionlint_typed_project_expressions::ExpressionOccurrence;
use actionlint_workflow_model::{InterpolatedSegment, InterpolatedText};

use crate::expression_rule_support::{character_name, owning_workflow, source_span};

const LONGEST_EXPRESSION_QUOTED_IN_A_MESSAGE: usize = 60;

pub struct ExpressionSyntax;

pub const INVALID_EXPRESSION_SYNTAX: RuleCode = RuleCode::new("invalid-syntax", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const EXPRESSION_EXCEEDS_MAXIMUM_LENGTH: RuleCode =
    RuleCode::new("expression-exceeds-maximum-length", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

impl Rule for ExpressionSyntax {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "expression-syntax",
        "Report expressions that the runner cannot parse",
        &[
            &INVALID_EXPRESSION_SYNTAX,
            &EXPRESSION_EXCEEDS_MAXIMUM_LENGTH,
        ],
    );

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
                syntax_error_wording(subject, error),
            );
        }
        check_length(subject, report);
    }
}

fn check_length(subject: &ExpressionOccurrence<'_>, report: &mut Reporter) {
    let expression = subject.expression;
    let own_length = runner_expression_length(&expression.text);
    if own_length > RUNNER_EXPRESSION_LENGTH_LIMIT {
        report.report(
            &EXPRESSION_EXCEEDS_MAXIMUM_LENGTH,
            expression.delimited_span,
            format!(
                "the expression is {own_length} characters long, and the runner rejects \
                 expressions longer than {RUNNER_EXPRESSION_LENGTH_LIMIT}"
            ),
        );
        return;
    }
    let Some(text) = subject.enclosing_text else {
        return;
    };
    let first_expression = text.segments.iter().find_map(|segment| match segment {
        InterpolatedSegment::Expression(first) => Some(first),
        InterpolatedSegment::Text(_) => None,
    });
    if !first_expression.is_some_and(|first| std::ptr::eq(first, expression)) {
        return;
    }
    let format_length = format_call_length(text);
    if format_length > RUNNER_EXPRESSION_LENGTH_LIMIT {
        report.report(
            &EXPRESSION_EXCEEDS_MAXIMUM_LENGTH,
            text.span,
            DiagnosticWording::stating(format!(
                "the runner turns this text into a format() expression of {format_length} \
                 characters, and it rejects expressions longer than {RUNNER_EXPRESSION_LENGTH_LIMIT}"
            ))
            .with_help("move the text into a file or an environment variable"),
        );
    }
}

/// The runner builds the `format()` call and validates it.
///
/// - building the call: [`TemplateReader.cs`, lines 598 to 621][format-call-build]
/// - validating the call: [`TemplateReader.cs`, line 622][format-call-validate]
///
/// [format-call-build]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L598-L621
/// [format-call-validate]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L622
fn format_call_length(text: &InterpolatedText) -> usize {
    let mut format = String::new();
    let mut arguments = String::new();
    let mut argument_index = 0_usize;
    for segment in &text.segments {
        match segment {
            InterpolatedSegment::Text(literal) => {
                for character in literal.value.chars() {
                    match character {
                        '\'' => format.push_str("''"),
                        '{' => format.push_str("{{"),
                        '}' => format.push_str("}}"),
                        other => format.push(other),
                    }
                }
            }
            InterpolatedSegment::Expression(expression) => {
                format.push_str(&format!("{{{argument_index}}}"));
                argument_index += 1;
                arguments.push_str(", ");
                arguments.push_str(expression.text.trim());
            }
        }
    }
    runner_expression_length(&format!("format('{format}'{arguments})"))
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

fn syntax_error_wording(
    subject: &ExpressionOccurrence<'_>,
    error: &SyntaxError,
) -> DiagnosticWording {
    let refusal = if owning_workflow(subject.owner).is_some() {
        "GitHub refuses this file"
    } else {
        "the runner refuses this action"
    };
    let written = subject.expression.text.trim();
    let statement = DiagnosticWording::stating(syntax_error_message(error, written, refusal));
    if matches!(error.kind, SyntaxErrorKind::IllegalCharacterInName { .. }) {
        statement.with_help("a name holds only letters, digits, \"_\" and \"-\"")
    } else if matches!(
        error.kind,
        SyntaxErrorKind::UnexpectedCharacterInExpression { found: '"' | '\\' }
    ) {
        statement.with_help("write a string in single quotes, such as 'text'")
    } else {
        statement
    }
}

fn expression_or_character(written: &str, character: char) -> String {
    let fits_in_a_message = written.chars().count() <= LONGEST_EXPRESSION_QUOTED_IN_A_MESSAGE
        && !written.chars().any(char::is_control);
    if fits_in_a_message {
        format!("\"{written}\"")
    } else {
        character_name(character)
    }
}

fn syntax_error_message(error: &SyntaxError, written: &str, refusal: &str) -> String {
    match &error.kind {
        SyntaxErrorKind::NulCharacter => "the expression contains U+0000".to_owned(),
        SyntaxErrorKind::UnexpectedEndOfInput => "the expression ends too early".to_owned(),
        SyntaxErrorKind::UnexpectedCharacterInExpression { found } => format!(
            "{} isn't valid inside ${{{{ }}}}, {refusal}",
            character_name(*found)
        ),
        SyntaxErrorKind::IllegalCharacterInName { found } => format!(
            "{} isn't valid here, {refusal}",
            expression_or_character(written, *found)
        ),
        SyntaxErrorKind::UnrecognizedNumber => "the runner cannot read this as a number".to_owned(),
        SyntaxErrorKind::NumberOutsideTheDoubleRange => {
            "the number lies outside the range of a double, and GitHub rejects it".to_owned()
        }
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
