use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::constant_condition_truth::{
    ConditionTruth, constant_truth_of_a_whole_condition,
};
use actionlint_github_actions_expressions::syntax::{Expression, ExpressionKind};

use crate::model::{Condition, EmbeddedExpression, InterpolatedSegment, InterpolatedText};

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
    expression.self_and_descendants_in_preorder().any(|node| {
        matches!(
            &node.kind,
            ExpressionKind::FunctionCall { function, .. }
                if matches!(
                    BuiltinFunction::from_spelling(&function.spelling),
                    Some(
                        BuiltinFunction::Success
                            | BuiltinFunction::Failure
                            | BuiltinFunction::Cancelled
                    )
                )
        )
    })
}
