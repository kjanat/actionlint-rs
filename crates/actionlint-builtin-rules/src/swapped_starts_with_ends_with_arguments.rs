use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_expression_syntax::ExpressionKind;
use actionlint_rule_api::{
    Expression, GithubRunEffect, ProposedEdit, ProposedFix, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata,
};
use actionlint_semantic_facts::ExpressionOccurrence;

use crate::expression_rule_support::{
    evaluated_subexpressions, source_span, verbatim_expression_text,
};

pub struct SwappedStartsWithEndsWithArguments;

pub const LITERAL_SEARCHED_FOR_COMPUTED_AFFIX: RuleCode = RuleCode {
    name: "literal-searched-for-computed-affix",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for SwappedStartsWithEndsWithArguments {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "swapped-startswith-endswith-arguments",
        description: "Report startsWith() and endsWith() calls that search a string literal for a computed value",
        codes: &[&LITERAL_SEARCHED_FOR_COMPUTED_AFFIX],
        code_families: &[],
    };

    /// Both functions search their first argument in the runner.
    ///
    /// - `startsWith()`: [`StartsWith.cs`, line 25][starts-with]
    /// - `endsWith()`: [`EndsWith.cs`, line 25][ends-with]
    ///
    /// [starts-with]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Functions/StartsWith.cs#L25
    /// [ends-with]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Functions/EndsWith.cs#L25
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for node in evaluated_subexpressions(&subject.expression.expression) {
            let ExpressionKind::FunctionCall {
                function,
                arguments,
            } = &node.kind
            else {
                continue;
            };
            let (position, affix) = match function.case_insensitive_name().as_str() {
                "startswith" => ("starts", "prefix"),
                "endswith" => ("ends", "suffix"),
                _ => continue,
            };
            let [searched, value] = arguments.as_slice() else {
                continue;
            };
            let ExpressionKind::StringLiteral(literal) = &searched.kind else {
                continue;
            };
            if is_literal(&value.kind) {
                continue;
            }
            let span = source_span(subject.expression, node.span);
            let message = DiagnosticWording::stating(format!(
                "{}() tests whether the string literal \"{literal}\" {position} with the second argument",
                function.spelling
            ))
            .with_help(format!(
                "to test the second argument for the {affix} \"{literal}\", swap the arguments"
            ));
            let first = verbatim_expression_text(subject.expression, searched.span);
            let second = verbatim_expression_text(subject.expression, value.span);
            match first.zip(second) {
                Some((first, second)) => report.report_with_fix(
                    &LITERAL_SEARCHED_FOR_COMPUTED_AFFIX,
                    span,
                    message,
                    ProposedFix {
                        title: format!("Swap the arguments of {}()", function.spelling),
                        applicability: FixApplicability::NeedsReview,
                        edits: vec![
                            ProposedEdit {
                                span: first.source_span,
                                replacement: second.text.to_owned(),
                            },
                            ProposedEdit {
                                span: second.source_span,
                                replacement: first.text.to_owned(),
                            },
                        ],
                    },
                ),
                None => report.report(&LITERAL_SEARCHED_FOR_COMPUTED_AFFIX, span, message),
            }
        }
    }
}

fn is_literal(kind: &ExpressionKind) -> bool {
    matches!(
        kind,
        ExpressionKind::StringLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::NullLiteral
    )
}
