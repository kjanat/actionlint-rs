use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_condition_truth::constant_condition_truth;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::LogicalOperator;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;

use crate::expression_rule_support::quoted_part_of;
use crate::expression_rule_support::source_span;
use crate::expression_rule_support::subexpressions;

pub struct UnsoundTernary;

pub const FALSY_MIDDLE_OPERAND: RuleCode = RuleCode::new("falsy-middle-operand", Severity::Error);

impl Rule for UnsoundTernary {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "unsound-ternary",
        "Report a && b || c expressions whose b is always falsy",
        &[&FALSY_MIDDLE_OPERAND],
    );

    /// `&&` returns its first falsy operand and `||` its first truthy one in the runner.
    ///
    /// - `&&`: [`And.cs`, lines 41 to 47][and]
    /// - `||`: [`Or.cs`, lines 41 to 50][or]
    ///
    /// [and]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/And.cs#L41-L47
    /// [or]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Or.cs#L41-L50
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for node in subexpressions(&subject.expression.expression) {
            let ExpressionKind::LogicalChain {
                operator: LogicalOperator::Or,
                operands,
            } = &node.kind
            else {
                continue;
            };
            let Some(ExpressionKind::LogicalChain {
                operator: LogicalOperator::And,
                operands: conjunction,
            }) = operands
                .first()
                .map(|first| &first.without_enclosing_parentheses().kind)
            else {
                continue;
            };
            let Some(middle) = conjunction.last() else {
                continue;
            };
            if conjunction.len() >= 2
                && constant_condition_truth(middle) == ConditionTruth::AlwaysFalse
            {
                report.report(
                    &FALSY_MIDDLE_OPERAND,
                    source_span(subject.expression, middle.span),
                    DiagnosticWording::stating(match operands.last() {
                        Some(fallback) if operands.len() == 2 => format!(
                            "{} counts as false, so the result is always {}",
                            quoted_part_of(subject.expression, middle.span),
                            quoted_part_of(subject.expression, fallback.span)
                        ),
                        _ => format!(
                            "{} counts as false, so the result always comes from after ||",
                            quoted_part_of(subject.expression, middle.span)
                        ),
                    })
                    .with_help("case() can return an empty or false value"),
                );
            }
        }
    }
}
