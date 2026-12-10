use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_syntax::{Expression as ExpressionTree, ExpressionKind};
use actionlint_expression_types::ExpressionAnalysis;
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_typed_project_expressions::{ExpressionMeaning, ExpressionOccurrence};

use crate::expression_rule_support::{source_span, subexpressions};
use crate::string_conditions::is_string_reference;
use crate::suspicious_expression_support::{ConditionField, condition_field};

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 782][mixed-type-comparisons-disabled]
///
/// [mixed-type-comparisons-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L782
pub struct MixedTypeComparisons;

pub const STRING_COMPARED_WITH_NUMBER_OR_BOOLEAN: RuleCode = RuleCode::new(
    "string-compared-with-number-or-boolean",
    Severity::Warning,
    GithubRunEffect::NoEffectOnTheRun,
);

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
                        "the condition compares a string with a number or boolean, and Actions converts the string to a number",
                    )
                    .with_help("compare with a string, or parse and validate the value with fromJSON()"),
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
