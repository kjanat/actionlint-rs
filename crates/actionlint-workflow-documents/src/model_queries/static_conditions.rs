use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_condition_truth::constant_condition_truth;
use actionlint_github_actions_expressions::constant_condition_truth::constant_truth_of_a_whole_condition;
use actionlint_github_actions_expressions::known_references::substituted;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::LogicalOperator;

use crate::model::Condition;
use crate::model::EmbeddedExpression;
use crate::model::InterpolatedSegment;
use crate::model::InterpolatedText;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StaticCondition {
    Absent,
    /// The step or job runs wherever one without `if` runs.
    ConstantTrue,
    ConstantFalse,
    DependsOnRuntime,
}

pub fn static_condition(condition: Option<&Condition>) -> StaticCondition {
    match condition {
        None | Some(Condition::Empty { .. }) => StaticCondition::Absent,
        Some(Condition::Implicit(expression) | Condition::SingleExpression(expression)) => {
            static_condition_of_an_expression(expression)
        }
        Some(Condition::Interpolated(text)) => static_condition_of_an_interpolated_text(text),
    }
}

/// The truth of a condition where `known_value` gives the values of some references.
pub fn static_condition_with_known_references(
    condition: Option<&Condition>,
    known_value: &dyn Fn(&[&str]) -> Option<RunnerExpressionValue>,
) -> StaticCondition {
    let expression = match condition {
        Some(Condition::Implicit(expression) | Condition::SingleExpression(expression))
            if expression.syntax_errors.is_empty() =>
        {
            substituted(&expression.expression, known_value)
        }
        None
        | Some(
            Condition::Implicit(_)
            | Condition::SingleExpression(_)
            | Condition::Interpolated(_)
            | Condition::Empty { .. },
        ) => return static_condition(condition),
    };
    match constant_truth_of_a_whole_condition(&expression) {
        ConditionTruth::AlwaysTrue => StaticCondition::ConstantTrue,
        ConditionTruth::AlwaysFalse => StaticCondition::ConstantFalse,
        ConditionTruth::DecidedAtRuntime if is_false_for_every_unknown_operand(&expression) => {
            StaticCondition::ConstantFalse
        }
        ConditionTruth::DecidedAtRuntime => StaticCondition::DependsOnRuntime,
    }
}

/// `&&` gives its first false operand, so one operand that is always false makes it false.
///
/// - [`And.cs`, lines 41 to 50][and]
///
/// [and]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/Expressions/Sdk/Operators/And.cs#L41-L50
fn is_false_for_every_unknown_operand(expression: &Expression) -> bool {
    match &expression.kind {
        ExpressionKind::Grouping { inner } => is_false_for_every_unknown_operand(inner),
        ExpressionKind::LogicalChain {
            operator: LogicalOperator::And,
            operands,
        } => operands.iter().any(is_false_for_every_unknown_operand),
        ExpressionKind::LogicalChain {
            operator: LogicalOperator::Or,
            operands,
        } => operands.iter().all(is_false_for_every_unknown_operand),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::MissingAfterSyntaxError => {
            constant_condition_truth(expression) == ConditionTruth::AlwaysFalse
        }
    }
}

fn static_condition_of_an_expression(expression: &EmbeddedExpression) -> StaticCondition {
    if !expression.syntax_errors.is_empty() {
        return StaticCondition::DependsOnRuntime;
    }
    match constant_truth_of_a_whole_condition(&expression.expression) {
        ConditionTruth::AlwaysTrue => StaticCondition::ConstantTrue,
        ConditionTruth::AlwaysFalse => StaticCondition::ConstantFalse,
        ConditionTruth::DecidedAtRuntime => StaticCondition::DependsOnRuntime,
    }
}

/// Text around an expression makes a non-empty string, which is true. GitHub still skips such a
/// step after a failed step.
///
/// ```yaml
/// if: x ${{ false }}               # runs 51732406286, 51732406278 and 51732406232 ran the
///                                  # step, the job and the composite step
/// if: x ${{ false }}               # run 51735185097 skipped the step after a failed step
/// if: x ${{ always() }}            # run 51735184941 ran the step after a failed step
/// if: "${{ false }} "              # run 51735185167 ran the composite step
/// if: "${{ false }} ${{ false }}"  # run 51735185095 ran the step
/// ```
///
/// A status function in the text replaces the check for a failed step:
/// [`WorkflowTemplateConverter.cs`, lines 1855 to 1868][status-function]. `always()` is the one
/// with a run.
///
/// [status-function]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L1855-L1868
fn static_condition_of_an_interpolated_text(text: &InterpolatedText) -> StaticCondition {
    let mut holds_text_around_the_expressions = false;
    for segment in &text.segments {
        match segment {
            InterpolatedSegment::Text(text) => {
                holds_text_around_the_expressions |= !text.value.is_empty();
            }
            InterpolatedSegment::Expression(expression) => {
                if !expression.syntax_errors.is_empty()
                    || calls_a_status_function_other_than_always(&expression.expression)
                {
                    return StaticCondition::DependsOnRuntime;
                }
            }
        }
    }
    if holds_text_around_the_expressions {
        StaticCondition::ConstantTrue
    } else {
        StaticCondition::DependsOnRuntime
    }
}

fn calls_a_status_function_other_than_always(expression: &Expression) -> bool {
    calls_one_of(
        expression,
        &[
            BuiltinFunction::Success,
            BuiltinFunction::Failure,
            BuiltinFunction::Cancelled,
        ],
    )
}

/// A job after a skipped need runs only when its `if` calls one of these functions, or runs
/// without success, as `!success()` does.
pub fn calls_a_status_function_that_can_be_true_after_a_skipped_need(
    condition: &Condition,
) -> bool {
    let calls_one = |expression: &EmbeddedExpression| {
        calls_one_of(
            &expression.expression,
            &[
                BuiltinFunction::Always,
                BuiltinFunction::Failure,
                BuiltinFunction::Cancelled,
            ],
        ) || can_be_true_without_success(&expression.expression)
    };
    match condition {
        Condition::Implicit(expression) | Condition::SingleExpression(expression) => {
            calls_one(expression)
        }
        Condition::Interpolated(text) => text.segments.iter().any(|segment| match segment {
            InterpolatedSegment::Expression(expression) => calls_one(expression),
            InterpolatedSegment::Text(_) => false,
        }),
        Condition::Empty { .. } => false,
    }
}

/// Whether the expression calls `success()` in a place other than its whole text or an operand of
/// `&&`.
fn can_be_true_without_success(expression: &Expression) -> bool {
    let calls_success = |part: &Expression| calls_one_of(part, &[BuiltinFunction::Success]);
    if let ExpressionKind::Grouping { inner } = &expression.kind {
        return can_be_true_without_success(inner);
    }
    if let ExpressionKind::LogicalChain {
        operator: LogicalOperator::And,
        operands,
    } = &expression.kind
    {
        return calls_success(expression)
            && operands
                .iter()
                .all(|operand| !calls_success(operand) || can_be_true_without_success(operand));
    }
    let is_the_call_itself = matches!(&expression.kind, ExpressionKind::FunctionCall { function, .. }
        if BuiltinFunction::from_spelling(&function.spelling) == Some(BuiltinFunction::Success));
    !is_the_call_itself && calls_success(expression)
}

fn calls_one_of(expression: &Expression, functions: &[BuiltinFunction]) -> bool {
    expression.self_and_descendants_in_preorder().any(|node| {
        matches!(
            &node.kind,
            ExpressionKind::FunctionCall { function, .. }
                if BuiltinFunction::from_spelling(&function.spelling)
                    .is_some_and(|called| functions.contains(&called))
        )
    })
}
