use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::syntax::Expression as ExpressionTree;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::type_inference::ExpressionAnalysis;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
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
use crate::string_conditions::is_string_reference;
use crate::suspicious_expression_support::ConditionField;
use crate::suspicious_expression_support::condition_field;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 782][mixed-type-comparisons-disabled]
///
/// [mixed-type-comparisons-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L782
pub struct MixedTypeComparisons;

pub const STRING_COMPARED_WITH_NUMBER_OR_BOOLEAN: RuleCode =
    RuleCode::new("string-compared-with-number-or-boolean", Severity::Warning);

impl Rule for MixedTypeComparisons {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "mixed-type-comparisons",
        "Report a workflow if condition that compares a string reference with a \
                      number or boolean literal",
        &[&STRING_COMPARED_WITH_NUMBER_OR_BOOLEAN],
    )
    .disabled_until_the_configuration_enables_it();

    /// The runner converts a string to a number when the other operand is a number or a boolean.
    ///
    /// - [`EvaluationResult.cs`, line 360][comparison-converts]
    ///
    /// [comparison-converts]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/EvaluationResult.cs#L360
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        match condition_field(subject.site) {
            ConditionField::WorkflowCondition => {}
            ConditionField::CompositeStepCondition | ConditionField::OtherField => return,
        }
        let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
            return;
        };
        for expression in subexpressions(&subject.expression.expression) {
            let ExpressionKind::Comparison { left, right, .. } = &expression.kind else {
                continue;
            };
            if string_meets_number_or_boolean(analysis, left, right)
                || string_meets_number_or_boolean(analysis, right, left)
            {
                report.report(
                    &STRING_COMPARED_WITH_NUMBER_OR_BOOLEAN,
                    source_span(subject.expression, expression.span),
                    DiagnosticWording::stating(
                        format!(
                        "{} compares text with a number or boolean, so GitHub turns the text into a number first",
                        quoted_part_of(subject.expression, expression.span)
                    ))
                    .with_help("compare it with a string, or read it with fromJSON() first"),
                );
            }
        }
    }
}

fn string_meets_number_or_boolean(
    analysis: &ExpressionAnalysis,
    string: &ExpressionTree,
    literal: &ExpressionTree,
) -> bool {
    is_string_reference(analysis, string)
        && matches!(
            literal.kind,
            ExpressionKind::BooleanLiteral(_)
                | ExpressionKind::IntegerLiteral(_)
                | ExpressionKind::FloatLiteral(_)
        )
}
