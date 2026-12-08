use actionlint_expression_semantics::{ContextName, ExpressionProblem};
use actionlint_semantic_facts::{ExpressionMeaning, ExpressionOccurrence};
use actionlint_source_text::Span;
use actionlint_workflow_model::EmbeddedExpression;

pub(crate) fn source_span(expression: &EmbeddedExpression, span_in_expression: Span) -> Span {
    expression
        .source_span_of(span_in_expression)
        .unwrap_or(expression.delimited_span)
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
