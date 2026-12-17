use actionlint_expression_syntax::{Expression, ExpressionKind, LogicalOperator};
use actionlint_expression_types::{
    BuiltinFunction, ConstantValue, ContextName, ExpressionProblem, evaluate_constant,
};
use actionlint_github_runner_compatibility::{LooseJsonValue, is_truthy};
use actionlint_source_text::Span;
use actionlint_typed_project_expressions::{ExpressionMeaning, ExpressionOccurrence};
use actionlint_workflow_model::EmbeddedExpression;

pub(crate) fn source_span(expression: &EmbeddedExpression, span_in_expression: Span) -> Span {
    expression
        .source_span_of(span_in_expression)
        .unwrap_or(expression.delimited_span)
}

pub(crate) struct VerbatimExpressionText<'expression> {
    pub(crate) source_span: Span,
    pub(crate) text: &'expression str,
}

pub(crate) fn verbatim_expression_text(
    expression: &EmbeddedExpression,
    span_in_expression: Span,
) -> Option<VerbatimExpressionText<'_>> {
    let source_span = expression.source_span_of(span_in_expression)?;
    let text = expression
        .text
        .get(span_in_expression.start().to_usize()..span_in_expression.end().to_usize())?;
    let copied_verbatim = usize::try_from(source_span.len()).ok() == Some(text.len());
    copied_verbatim.then_some(VerbatimExpressionText { source_span, text })
}

pub(crate) fn analyzed_problems<'occurrence>(
    occurrence: &'occurrence ExpressionOccurrence<'_>,
) -> &'occurrence [ExpressionProblem] {
    match &occurrence.meaning {
        ExpressionMeaning::Analyzed(analysis) => &analysis.problems,
        ExpressionMeaning::NotAnalyzedBecauseOfSyntaxErrors => &[],
    }
}

pub(crate) fn quoted_list<'item>(items: impl IntoIterator<Item = &'item str>) -> String {
    items
        .into_iter()
        .map(|item| format!("\"{item}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn context_list(contexts: &[ContextName]) -> String {
    quoted_list(contexts.iter().map(|context| context.name()))
}

pub(crate) fn character_name(character: char) -> String {
    if character.is_ascii_graphic() {
        format!("\"{character}\"")
    } else {
        format!("U+{:04X}", u32::from(character))
    }
}

pub(crate) fn subexpressions(expression: &Expression) -> Vec<&Expression> {
    let mut pending = vec![expression];
    let mut visited = Vec::new();
    while let Some(next) = pending.pop() {
        visited.push(next);
        pending.extend(next.children().into_iter().rev());
    }
    visited
}

fn literal_truthiness(expression: &Expression) -> Option<bool> {
    match &expression.kind {
        ExpressionKind::NullLiteral => Some(false),
        ExpressionKind::BooleanLiteral(value) => Some(*value),
        ExpressionKind::IntegerLiteral(value) => Some(*value != 0),
        ExpressionKind::FloatLiteral(value) => Some(*value != 0.0 && !value.is_nan()),
        ExpressionKind::StringLiteral(text) => Some(!text.is_empty()),
        ExpressionKind::Grouping { inner } => literal_truthiness(inner),
        ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

/// The runner skips the operands after a deciding operand.
///
/// - `&&`: [`And.cs`, line 41][and]
/// - `||`: [`Or.cs`, line 41][or]
///
/// [and]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/And.cs#L41
/// [or]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Or.cs#L41
pub(crate) fn evaluated_subexpressions(expression: &Expression) -> Vec<&Expression> {
    let mut pending = vec![expression];
    let mut visited = Vec::new();
    while let Some(next) = pending.pop() {
        visited.push(next);
        let children = if let ExpressionKind::LogicalChain { operator, operands } = &next.kind {
            let deciding = matches!(operator, LogicalOperator::Or);
            let evaluated = operands
                .iter()
                .position(|operand| literal_truthiness(operand) == Some(deciding))
                .map_or(operands.len(), |index| index + 1);
            operands.iter().take(evaluated).collect()
        } else {
            next.children()
        };
        pending.extend(children.into_iter().rev());
    }
    visited
}

/// The runner stops at the first operand of `&&` that is falsy and at the first operand of `||`
/// that is truthy, and evaluates none of the operands after it.
///
/// ```yaml
/// if: ${{ false && fromJSON('bad') }}  # run 49976527338 skipped the step
/// if: ${{ true || fromJSON('bad') }}   # run 49976527299 ran the step
/// if: ${{ fromJSON('bad') && false }}  # run 49976527321 failed the step in fromJSON
/// ```
pub(crate) fn operand_spans_the_runner_never_evaluates(expression: &Expression) -> Vec<Span> {
    let mut never_evaluated = Vec::new();
    collect_operands_the_runner_never_evaluates(expression, &mut never_evaluated);
    never_evaluated
}

fn collect_operands_the_runner_never_evaluates(
    expression: &Expression,
    never_evaluated: &mut Vec<Span>,
) {
    if let ExpressionKind::FunctionCall {
        function,
        arguments,
    } = &expression.kind
        && BuiltinFunction::from_spelling(&function.spelling) == Some(BuiltinFunction::Case)
    {
        collect_case_branches_the_runner_never_evaluates(arguments, never_evaluated);
        return;
    }
    let ExpressionKind::LogicalChain { operator, operands } = &expression.kind else {
        for child in expression.children() {
            collect_operands_the_runner_never_evaluates(child, never_evaluated);
        }
        return;
    };
    for (position, operand) in operands.iter().enumerate() {
        collect_operands_the_runner_never_evaluates(operand, never_evaluated);
        let stops_the_chain = match evaluate_constant(operand) {
            ConstantValue::Known(value) => match operator {
                LogicalOperator::And => !is_truthy(&value),
                LogicalOperator::Or => is_truthy(&value),
            },
            ConstantValue::DependsOnRuntime => false,
        };
        if stops_the_chain {
            never_evaluated.extend(operands[position + 1..].iter().map(|later| later.span));
            return;
        }
    }
}

/// `case()` evaluates its predicates in order, and only the value after the first true predicate,
/// or the default when none is true.
///
/// ```yaml
/// if: ${{ case(true, 'a', fromJSON('bad')) == 'a' }}   # run 49977279261 ran the step
/// if: ${{ case(false, fromJSON('bad'), 'b') == 'b' }}  # run 49977279374 ran the step
/// if: ${{ case(fromJSON('bad'), 'a', 'b') == 'a' }}    # run 49977280446 failed the step
/// ```
fn collect_case_branches_the_runner_never_evaluates(
    arguments: &[Expression],
    never_evaluated: &mut Vec<Span>,
) {
    let (pairs, default) = arguments.as_chunks::<2>();
    for [predicate, value] in pairs {
        collect_operands_the_runner_never_evaluates(predicate, never_evaluated);
        match evaluate_constant(predicate) {
            ConstantValue::Known(LooseJsonValue::Boolean(true)) => {
                collect_operands_the_runner_never_evaluates(value, never_evaluated);
                let chosen_end = value.span.end();
                never_evaluated.extend(
                    arguments
                        .iter()
                        .filter(|later| later.span.start() >= chosen_end)
                        .map(|later| later.span),
                );
                return;
            }
            ConstantValue::Known(LooseJsonValue::Boolean(false)) => {
                never_evaluated.push(value.span)
            }
            ConstantValue::Known(_) | ConstantValue::DependsOnRuntime => {
                collect_operands_the_runner_never_evaluates(value, never_evaluated);
            }
        }
    }
    for default in default {
        collect_operands_the_runner_never_evaluates(default, never_evaluated);
    }
}
