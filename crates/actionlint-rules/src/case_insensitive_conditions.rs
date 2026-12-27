use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::syntax::ComparisonOperator;
use actionlint_github_actions_expressions::syntax::Expression as ExpressionTree;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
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
use crate::suspicious_expression_support::ConditionField;
use crate::suspicious_expression_support::condition_field;
use crate::suspicious_expression_support::static_reference_path;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 76][case-insensitive-conditions-disabled]
///
/// [case-insensitive-conditions-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L76
pub struct CaseInsensitiveConditions;

pub const CASE_INSENSITIVE_IDENTITY_COMPARISON: RuleCode =
    RuleCode::new("case-insensitive-identity-comparison", Severity::Warning);

const IDENTITY_REFERENCES: [&str; 11] = [
    "github.ref",
    "github.ref_name",
    "github.head_ref",
    "github.base_ref",
    "github.actor",
    "github.triggering_actor",
    "github.event.sender.login",
    "github.event.deployment.environment",
    "github.event.label.name",
    "github.event.pull_request.head.ref",
    "github.event.pull_request.base.ref",
];

impl Rule for CaseInsensitiveConditions {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "case-insensitive-conditions",
        "Report a workflow if condition that compares a ref, an identity, a label or \
                      an environment with a string literal",
        &[&CASE_INSENSITIVE_IDENTITY_COMPARISON],
    )
    .disabled_until_the_configuration_enables_it();

    /// The runner compares strings without case.
    ///
    /// - `==`: [`EvaluationResult.cs`, line 256][equality-ignores-case]
    /// - `startsWith`: [`StartsWith.cs`, line 23][starts-with-ignores-case]
    ///
    /// [equality-ignores-case]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/EvaluationResult.cs#L256
    /// [starts-with-ignores-case]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/StartsWith.cs#L23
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
        let ExpressionMeaning::Analyzed(_) = &subject.meaning else {
            return;
        };
        for expression in subexpressions(&subject.expression.expression) {
            let Some((left, right)) = compared_operands(expression) else {
                continue;
            };
            if identity_meets_literal(left, right) {
                report.report(
                    &CASE_INSENSITIVE_IDENTITY_COMPARISON,
                    source_span(subject.expression, expression.span),
                    format!(
                        "{} ignores the difference between upper and lower case",
                        quoted_part_of(subject.expression, expression.span)
                    ),
                );
            }
        }
    }
}

fn compared_operands(expression: &ExpressionTree) -> Option<(&ExpressionTree, &ExpressionTree)> {
    if let ExpressionKind::Comparison {
        operator: ComparisonOperator::Equal | ComparisonOperator::NotEqual,
        left,
        right,
    } = &expression.kind
    {
        return Some((left, right));
    }
    let ExpressionKind::FunctionCall {
        function,
        arguments,
    } = &expression.kind
    else {
        return None;
    };
    let string_function = matches!(
        BuiltinFunction::from_spelling(&function.spelling),
        Some(BuiltinFunction::Contains | BuiltinFunction::StartsWith | BuiltinFunction::EndsWith)
    );
    if string_function && let [first, second] = &arguments[..] {
        return Some((first, second));
    }
    None
}

fn identity_meets_literal(left: &ExpressionTree, right: &ExpressionTree) -> bool {
    let is_identity = |operand: &ExpressionTree| {
        static_reference_path(operand)
            .is_some_and(|path| IDENTITY_REFERENCES.contains(&path.as_str()))
    };
    let is_literal =
        |operand: &ExpressionTree| matches!(operand.kind, ExpressionKind::StringLiteral(_));
    is_identity(left) && is_literal(right) || is_identity(right) && is_literal(left)
}
