use std::ops::Range;

use actionlint_github_actions_expressions::syntax::{Expression, SyntaxError};
use actionlint_source_text::Span;
use actionlint_yaml_syntax::{CoreSchemaScalarKind, ScalarSourceMap, ScalarStyle};

#[derive(Debug, Clone, PartialEq)]
pub enum TemplateScalar<'yaml> {
    Literal(LiteralScalar<'yaml>),
    SingleExpression(TemplateExpression<'yaml>),
    ExpressionStringLiteral(ExpressionStringLiteral<'yaml>),
    InsertDirective(InsertDirective),
    Interpolated(InterpolatedString<'yaml>),
}

impl<'yaml> TemplateScalar<'yaml> {
    pub fn expressions(&self) -> Vec<&TemplateExpression<'yaml>> {
        match self {
            Self::Literal(_) | Self::InsertDirective(_) => Vec::new(),
            Self::SingleExpression(expression) => vec![expression],
            Self::ExpressionStringLiteral(literal) => vec![&literal.expression],
            Self::Interpolated(interpolated) => interpolated.expressions().collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiteralScalar<'yaml> {
    pub value: &'yaml str,
    pub style: ScalarStyle,
    pub core_schema_kind: CoreSchemaScalarKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionStringLiteral<'yaml> {
    pub expression: TemplateExpression<'yaml>,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertDirective {
    pub delimited_span: Span,
    pub inner_span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InterpolatedString<'yaml> {
    pub segments: Vec<InterpolationSegment<'yaml>>,
}

impl<'yaml> InterpolatedString<'yaml> {
    pub fn expressions(&self) -> impl Iterator<Item = &TemplateExpression<'yaml>> {
        self.segments.iter().filter_map(|segment| match segment {
            InterpolationSegment::Text(_) => None,
            InterpolationSegment::Expression(expression) => Some(expression),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum InterpolationSegment<'yaml> {
    Text(TextSegment<'yaml>),
    Expression(TemplateExpression<'yaml>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSegment<'yaml> {
    pub text: &'yaml str,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateExpression<'yaml> {
    pub delimited_span: Span,
    pub inner_span: Span,
    pub inner_text: &'yaml str,
    pub expression: Expression,
    pub syntax_errors: Vec<SyntaxError>,
    scalar_source_map: &'yaml ScalarSourceMap,
    inner_decoded_range: Range<usize>,
}

impl<'yaml> TemplateExpression<'yaml> {
    pub(crate) fn new(
        source_map: &'yaml ScalarSourceMap,
        decoded_value: &'yaml str,
        delimited: Range<usize>,
        inner: Range<usize>,
        fallback_span: Span,
    ) -> Self {
        let inner_text = decoded_value.get(inner.clone()).unwrap_or_default();
        let parsed = actionlint_github_actions_expressions::syntax::parse_expression(inner_text);
        Self {
            delimited_span: source_span_or(source_map, delimited, fallback_span),
            inner_span: source_span_or(source_map, inner.clone(), fallback_span),
            inner_text,
            expression: parsed.expression,
            syntax_errors: parsed.errors,
            scalar_source_map: source_map,
            inner_decoded_range: inner,
        }
    }

    pub fn inner_decoded_range(&self) -> Range<usize> {
        self.inner_decoded_range.clone()
    }

    pub fn scalar_source_map(&self) -> &'yaml ScalarSourceMap {
        self.scalar_source_map
    }

    pub fn source_span_of(&self, span_in_expression: Span) -> Option<Span> {
        let start = span_in_expression.start().to_usize();
        let end = span_in_expression.end().to_usize();
        if end > self.inner_text.len() {
            return None;
        }
        let inner_start = self.inner_decoded_range.start;
        self.scalar_source_map
            .source_span_of_decoded_range(inner_start + start..inner_start + end)
    }
}

pub(crate) fn source_span_or(
    source_map: &ScalarSourceMap,
    decoded: Range<usize>,
    fallback_span: Span,
) -> Span {
    source_map
        .source_span_of_decoded_range(decoded)
        .unwrap_or(fallback_span)
}
