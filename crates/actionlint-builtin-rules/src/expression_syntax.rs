use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::syntax::RUNNER_EXPRESSION_LENGTH_LIMIT;
use actionlint_github_actions_expressions::syntax::SyntaxError;
use actionlint_github_actions_expressions::syntax::SyntaxErrorKind;
use actionlint_github_actions_expressions::syntax::TokenKind;
use actionlint_github_actions_expressions::syntax::parse_expression;
use actionlint_github_actions_expressions::syntax::runner_expression_length;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::InterpolatedSegment;
use actionlint_workflow_documents::model::InterpolatedText;

use crate::expression_rule_support::character_name;
use crate::expression_rule_support::quoted_part_of;
use crate::expression_rule_support::source_span;
use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::report_with_fix_when_available;
use crate::source_text_edits::single_quotes_fit_the_scalar_around;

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
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for error in &subject.expression.syntax_errors {
            let fix = single_quotes_fix(context, subject.expression, error);
            report_with_fix_when_available(
                report,
                &INVALID_EXPRESSION_SYNTAX,
                source_span(subject.expression, error.span),
                syntax_error_wording(subject, error),
                fix,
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
                "this expression has {own_length} characters, the maximum is {RUNNER_EXPRESSION_LENGTH_LIMIT}"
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
                "GitHub turns this text into an expression of {format_length} characters, the maximum is {RUNNER_EXPRESSION_LENGTH_LIMIT}"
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
    DiagnosticWording::stating(syntax_error_message(
        error,
        &quoted_part_of(subject.expression, error.span),
    ))
}

/// An expression that writes each of its strings in double quotes means the same with single ones.
fn single_quotes_fix(
    context: &RuleContext<'_, Expression>,
    expression: &EmbeddedExpression,
    error: &SyntaxError,
) -> Option<ProposedFix> {
    if !matches!(
        error.kind,
        SyntaxErrorKind::UnexpectedCharacterInExpression { found: '"' }
    ) || expression.text.contains(['\'', '\\'])
    {
        return None;
    }
    let with_single_quotes = expression.text.replace('"', "'");
    if !parse_expression(&with_single_quotes).errors.is_empty() {
        return None;
    }
    let document = context.scope().document;
    if editable_source_text(context, expression.inner_span)? != expression.text
        || !single_quotes_fit_the_scalar_around(
            &document.layout().yaml_stream,
            expression.inner_span,
        )
    {
        return None;
    }
    Some(ProposedFix {
        title: "Put the strings in single quotes".to_owned(),
        applicability: FixApplicability::Safe,
        edits: vec![ProposedEdit {
            span: expression.inner_span,
            replacement: with_single_quotes,
        }],
    })
}

fn syntax_error_message(error: &SyntaxError, part: &str) -> String {
    match &error.kind {
        SyntaxErrorKind::NulCharacter => "the expression contains U+0000".to_owned(),
        SyntaxErrorKind::UnexpectedCharacterInExpression { found: '"' } => {
            "strings inside ${{ }} need single quotes, this one has double quotes".to_owned()
        }
        SyntaxErrorKind::UnexpectedCharacterInExpression { found } => {
            format!("${{{{ }}}} can't contain {}", character_name(*found))
        }
        SyntaxErrorKind::IllegalCharacterInName { found } => format!(
            "{part} can't have {} in it, a name is only letters, digits, \"_\" and \"-\"",
            character_name(*found)
        ),
        SyntaxErrorKind::UnrecognizedNumber => format!("{part} is not a number"),
        SyntaxErrorKind::NumberOutsideTheDoubleRange => {
            format!("{part} is larger than any number an expression can hold")
        }
        SyntaxErrorKind::UnterminatedStringLiteral => format!("{part} has no closing single quote"),
        SyntaxErrorKind::UnexpectedInputInClosingBraces { .. } => {
            "\"}\" can't stand alone in an expression, \"}}\" ends it".to_owned()
        }
        SyntaxErrorKind::UnexpectedInputInEqualityOperator { .. } => {
            "\"=\" should be \"==\"".to_owned()
        }
        SyntaxErrorKind::UnexpectedInputInAndOperator { .. } => "\"&\" should be \"&&\"".to_owned(),
        SyntaxErrorKind::UnexpectedInputInOrOperator { .. } => "\"|\" should be \"||\"".to_owned(),
        SyntaxErrorKind::UnexpectedTokenInsteadOfOperand { found } => {
            format!("a value is missing before {}", token_name(*found))
        }
        SyntaxErrorKind::UnexpectedTokenAfterDot { .. } => {
            "a name is missing after \".\"".to_owned()
        }
        SyntaxErrorKind::UnexpectedTokenInsteadOfClosingBracket { found } => {
            format!("\"]\" is missing before {}", token_name(*found))
        }
        SyntaxErrorKind::UnexpectedTokenInsteadOfClosingParenthesis { found } => {
            format!("\")\" is missing before {}", token_name(*found))
        }
        SyntaxErrorKind::UnexpectedTokenInFunctionArguments { found } => {
            format!("\",\" or \")\" is missing before {}", token_name(*found))
        }
        SyntaxErrorKind::TokensAfterExpression { remaining } => match remaining.first() {
            Some(
                closing
                @ (TokenKind::RightParenthesis | TokenKind::RightBracket | TokenKind::Comma),
            ) => format!("{} has no opening bracket before it", token_name(*closing)),
            Some(_) | None => format!("an operator is missing before {part}"),
        },
        SyntaxErrorKind::ExpressionDepthExceedsRunnerLimit { limit } => {
            format!("this expression is nested too deep, the maximum is {limit} levels")
        }
        SyntaxErrorKind::NestingDepthExceedsParserLimit { limit } => {
            format!("this expression is nested too deep, the maximum is {limit} levels")
        }
        SyntaxErrorKind::ClosingBracesBeforeEndOfText => {
            "the expression stops at this \"}}\", and there is more after it".to_owned()
        }
    }
}
