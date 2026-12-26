use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;

use crate::expression_rule_support::evaluated_subexpressions;
use crate::expression_rule_support::quoted_part_of;
use crate::expression_rule_support::source_span;
use crate::expression_rule_support::verbatim_expression_text;

pub struct SwappedStartsWithEndsWithArguments;

pub const LITERAL_SEARCHED_FOR_COMPUTED_AFFIX: RuleCode =
    RuleCode::new("literal-searched-for-computed-affix", Severity::Warning);

impl Rule for SwappedStartsWithEndsWithArguments {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "swapped-startswith-endswith-arguments",
        "Report startsWith() and endsWith() calls that search a string literal for a computed value",
        &[&LITERAL_SEARCHED_FOR_COMPUTED_AFFIX],
    );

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
            let affix = match function.case_insensitive_name().as_str() {
                "startswith" => "prefix",
                "endswith" => "suffix",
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
            let first = verbatim_expression_text(subject.expression, searched.span);
            let second = verbatim_expression_text(subject.expression, value.span);
            let written_arguments = first.zip(second);
            let message = DiagnosticWording::stating(format!(
                "{}() looks for {} at the {} of {}, the arguments look swapped",
                function.spelling,
                quoted_part_of(subject.expression, value.span),
                if affix == "prefix" { "start" } else { "end" },
                quoted_part_of(subject.expression, searched.span)
            ));
            let message = if written_arguments.is_none() {
                message.with_help(format!("the {affix} \"{literal}\" goes second"))
            } else {
                message
            };
            match written_arguments {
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
