use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_condition_truth::constant_condition_truth;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_problems::ExpressionProblem;
use actionlint_github_actions_expressions::known_references::substituted;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::runner_values::is_truthy;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::LogicalOperator;
use actionlint_github_actions_expressions::type_inference::ExpressionAnalysis;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::StepSite;
use actionlint_project_model::github_event_payloads::declared_event_names;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::TriggerEventName;
use actionlint_workflow_documents::model::Workflow;

pub(crate) fn source_span(expression: &EmbeddedExpression, span_in_expression: Span) -> Span {
    expression
        .source_span_of(span_in_expression)
        .unwrap_or(expression.delimited_span)
}

/// The text of a part of an expression in quotes, or a string literal in its own quotes.
///
/// A long text and a text with characters that a reader can't see give `this expression`.
pub(crate) fn quoted_part_of(expression: &EmbeddedExpression, part: Span) -> String {
    expression
        .text
        .get(part.start().to_usize()..part.end().to_usize())
        .map(str::trim)
        .and_then(|text| {
            let quoted = quoted_short_visible_text(text)?;
            Some(
                if text.len() > 1 && text.starts_with('\'') && text.ends_with('\'') {
                    text.to_owned()
                } else {
                    quoted
                },
            )
        })
        .unwrap_or_else(|| "this expression".to_owned())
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

/// The expression whose property stands at `property_span`, as `.name` or as `['name']`.
pub(crate) fn receiver_of_property_at(
    expression: &Expression,
    property_span: Span,
) -> Option<&Expression> {
    receiver_among(expression, property_span, &mut |_| {})
}

fn receiver_among<'expression>(
    expression: &'expression Expression,
    property_span: Span,
    entered: &mut impl FnMut(&Expression),
) -> Option<&'expression Expression> {
    entered(expression);
    if let Some((receiver, span)) = receiver_and_span_of_a_named_property(expression)
        && span == property_span
    {
        return Some(receiver);
    }
    expression
        .children()
        .into_iter()
        .filter(|child| child.span.contains_span(property_span))
        .find_map(|child| receiver_among(child, property_span, entered))
}

pub(crate) fn receiver_and_span_of_a_named_property(
    expression: &Expression,
) -> Option<(&Expression, Span)> {
    match &expression.kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            Some((receiver, property.span))
        }
        ExpressionKind::IndexAccess { operand, index }
            if matches!(index.kind, ExpressionKind::StringLiteral(_)) =>
        {
            Some((operand, index.span))
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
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
    let mut list = String::new();
    add_quoted_list(&mut list, items);
    list
}

pub(crate) fn add_quoted_list<'item>(
    text: &mut String,
    items: impl IntoIterator<Item = &'item str>,
) {
    let mut items = items.into_iter();
    let Some(first) = items.next() else {
        return;
    };
    text.push('"');
    text.push_str(first);
    items.for_each(|item| {
        text.push_str("\", \"");
        text.push_str(item);
    });
    text.push('"');
}

pub(crate) fn context_list(contexts: &[ContextName]) -> String {
    quoted_list(contexts.iter().map(|context| context.name()))
}

pub(crate) fn character_name(character: char) -> String {
    match character {
        ' ' => "a space".to_owned(),
        '\t' => "a tab".to_owned(),
        visible if visible.is_ascii_graphic() => format!("\"{visible}\""),
        other => format!("U+{:04X}", u32::from(other)),
    }
}

const LONGEST_EXPRESSION_QUOTED_IN_A_MESSAGE: usize = 60;

/// The text in quotes when it is short and every character in it is visible.
pub(crate) fn quoted_short_visible_text(text: &str) -> Option<String> {
    let every_character_is_visible = text
        .chars()
        .all(|character| character == ' ' || character.is_ascii_graphic());
    (every_character_is_visible && text.len() <= LONGEST_EXPRESSION_QUOTED_IN_A_MESSAGE)
        .then(|| format!("\"{text}\""))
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
            let deciding = match operator {
                LogicalOperator::And => ConditionTruth::AlwaysFalse,
                LogicalOperator::Or => ConditionTruth::AlwaysTrue,
            };
            let evaluated = operands
                .iter()
                .position(|operand| constant_condition_truth(operand) == deciding)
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
pub(crate) fn operand_spans_the_runner_never_evaluates(
    expression: &Expression,
    known: EventNamesAndSubexpressionTypes<'_>,
) -> Vec<Span> {
    let mut never_evaluated = Vec::new();
    collect_operands_the_runner_never_evaluates(expression, known, &mut never_evaluated);
    never_evaluated
}

pub(crate) fn owning_workflow(owner: ExpressionOwner<'_>) -> Option<&Workflow> {
    match owner {
        ExpressionOwner::Workflow { workflow }
        | ExpressionOwner::Job { workflow, .. }
        | ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::Job { workflow, .. },
            ..
        }) => Some(workflow),
        ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::CompositeAction { .. },
            ..
        })
        | ExpressionOwner::ActionManifest { .. } => None,
    }
}

pub(crate) fn owning_job(owner: ExpressionOwner<'_>) -> Option<&Job> {
    match owner {
        ExpressionOwner::Job { job, .. }
        | ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::Job { job, .. },
            ..
        }) => Some(job),
        ExpressionOwner::Workflow { .. }
        | ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::CompositeAction { .. },
            ..
        })
        | ExpressionOwner::ActionManifest { .. } => None,
    }
}

/// The event names a run can have and the types of the subexpressions of an expression.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EventNamesAndSubexpressionTypes<'known> {
    pub(crate) possible_event_names: PossibleEventNames<'known>,
    pub(crate) analysis: Option<&'known ExpressionAnalysis>,
}

/// The values `github.event_name` can hold in a run of the workflow that declares an expression.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PossibleEventNames<'names> {
    Any,
    OneOf(&'names [&'static str]),
}

/// A workflow with the `workflow_call` trigger runs with the event name of its caller.
///
/// - [`projection.go`, lines 64 to 68][caller-event]
///
/// [caller-event]: https://github.com/kjanat/actionlint/blob/3645905b51cca660d80b73cef1aa06de9b4ad43e/internal/model/contexts/events/projection.go#L64-L68
pub(crate) fn event_names_a_run_of_the_workflow_can_have(
    workflow: Option<&Workflow>,
) -> Option<Vec<&'static str>> {
    let triggers = &workflow?.triggers.as_ref()?.triggers;
    let every_event_is_known = triggers
        .iter()
        .all(|trigger| matches!(trigger.event.value, TriggerEventName::Known(_)));
    let names = declared_event_names(workflow?);
    (every_event_is_known && !names.is_empty() && !names.contains(&"workflow_call"))
        .then_some(names)
}

fn value_in_every_run(
    expression: &Expression,
    known: EventNamesAndSubexpressionTypes<'_>,
) -> Option<RunnerExpressionValue> {
    if let ConstantValue::Known(value) = evaluate_constant(expression) {
        return Some(value);
    }
    let PossibleEventNames::OneOf(event_names) = known.possible_event_names else {
        return None;
    };
    let mut values = event_names.iter().map(|event_name| {
        match evaluate_constant(&substituted(expression, &|path| match path {
            ["github", "event_name"] => {
                Some(RunnerExpressionValue::String((*event_name).to_owned()))
            }
            [..] => None,
        })) {
            ConstantValue::Known(value) => Some(value),
            ConstantValue::DependsOnRuntime => None,
        }
    });
    let first = values.next()??;
    values
        .all(|value| value.as_ref() == Some(&first))
        .then_some(first)
}

/// The runner gives null for an index on a scalar and evaluates no index there.
///
/// - [`Index.cs`, lines 55 to 62][scalar-receiver]
///
/// [scalar-receiver]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Sdk/DTExpressions2/Expressions2/Sdk/Operators/Index.cs#L55-L62
fn holds_a_scalar_in_every_run(
    expression: &Expression,
    known: EventNamesAndSubexpressionTypes<'_>,
) -> bool {
    if value_in_every_run(expression, known).is_some_and(|value| !value.is_composite()) {
        return true;
    }
    known
        .analysis
        .and_then(|analysis| analysis.type_of_subexpression(expression))
        .is_some_and(|value_type| {
            matches!(
                value_type,
                ValueType::Null | ValueType::Boolean | ValueType::Number | ValueType::String
            )
        })
}

fn collect_operands_the_runner_never_evaluates(
    expression: &Expression,
    known: EventNamesAndSubexpressionTypes<'_>,
    never_evaluated: &mut Vec<Span>,
) {
    if let ExpressionKind::IndexAccess { operand, index } = &expression.kind
        && holds_a_scalar_in_every_run(operand, known)
    {
        collect_operands_the_runner_never_evaluates(operand, known, never_evaluated);
        never_evaluated.push(index.span);
        return;
    }
    if let ExpressionKind::FunctionCall {
        function,
        arguments,
    } = &expression.kind
        && BuiltinFunction::from_spelling(&function.spelling) == Some(BuiltinFunction::Case)
    {
        collect_case_branches_the_runner_never_evaluates(arguments, known, never_evaluated);
        return;
    }
    let ExpressionKind::LogicalChain { operator, operands } = &expression.kind else {
        for child in expression.children() {
            collect_operands_the_runner_never_evaluates(child, known, never_evaluated);
        }
        return;
    };
    for (position, operand) in operands.iter().enumerate() {
        collect_operands_the_runner_never_evaluates(operand, known, never_evaluated);
        let stops_the_chain =
            value_in_every_run(operand, known).is_some_and(|value| match operator {
                LogicalOperator::And => !is_truthy(&value),
                LogicalOperator::Or => is_truthy(&value),
            });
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
    known: EventNamesAndSubexpressionTypes<'_>,
    never_evaluated: &mut Vec<Span>,
) {
    let (pairs, default) = arguments.as_chunks::<2>();
    for [predicate, value] in pairs {
        collect_operands_the_runner_never_evaluates(predicate, known, never_evaluated);
        match value_in_every_run(predicate, known) {
            Some(RunnerExpressionValue::Boolean(true)) => {
                collect_operands_the_runner_never_evaluates(value, known, never_evaluated);
                let chosen_end = value.span.end();
                never_evaluated.extend(
                    arguments
                        .iter()
                        .filter(|later| later.span.start() >= chosen_end)
                        .map(|later| later.span),
                );
                return;
            }
            Some(RunnerExpressionValue::Boolean(false)) => never_evaluated.push(value.span),
            Some(_) | None => {
                collect_operands_the_runner_never_evaluates(value, known, never_evaluated);
            }
        }
    }
    for default in default {
        collect_operands_the_runner_never_evaluates(default, known, never_evaluated);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_github_actions_expressions::syntax::parse_expression;

    #[test]
    fn a_property_is_found_in_a_long_chain_without_a_look_into_the_other_operands() {
        let expressions_entered = [2, 500].map(|operand_count: usize| {
            let text = vec!["github.actor"; operand_count].join(" || ");
            let parsed = parse_expression(&text);
            let end = text.len();
            let last_property = Span::between_offsets_saturating(end - "actor".len(), end);
            let mut entered = 0;
            let receiver = receiver_among(&parsed.expression, last_property, &mut |_| entered += 1);
            let receiver = receiver.map(|receiver| {
                &text[receiver.span.start().to_usize()..receiver.span.end().to_usize()]
            });
            similar_asserts::assert_eq!(actual: receiver, expected: Some("github"));
            entered
        });
        similar_asserts::assert_eq!(actual: expressions_entered, expected: [2, 2]);
    }
}
