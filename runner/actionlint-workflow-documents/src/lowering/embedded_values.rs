use std::ops::Range;

use crate::model::EmbeddedExpression;
use crate::model::ExpressionDelimiters;
use crate::model::InterpolatedSegment;
use crate::model::InterpolatedText;
use crate::model::ScalarValue;
use crate::model::Spanned;
use crate::model::TextSourceMap;
use crate::model::TextSourceOrigin;
use crate::model::TextSourceSegment;
use crate::template_tree::ExpressionStringLiteral;
use crate::template_tree::InterpolatedString;
use crate::template_tree::InterpolationSegment;
use crate::template_tree::LiteralScalar;
use crate::template_tree::TemplateExpression;
use crate::template_tree::TemplateNode;
use actionlint_actions_expressions::syntax::parse_expression;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::ScalarNode;
use actionlint_yaml_syntax::ScalarSourceMap;
use actionlint_yaml_syntax::ScalarSourceSegmentOrigin;

pub(crate) fn text_source_map_of_scalar(scalar: &ScalarNode) -> TextSourceMap {
    text_source_map(
        &scalar.source_map,
        0..scalar.value.len(),
        scalar.content_span.end(),
    )
}

fn text_source_map(
    scalar_source_map: &ScalarSourceMap,
    decoded: Range<usize>,
    fallback_source_end: ByteOffset,
) -> TextSourceMap {
    let source_end = scalar_source_map
        .source_offset_of_decoded_offset(decoded.end)
        .unwrap_or(fallback_source_end);
    let text_length = ByteOffset::from_usize_saturating(decoded.len());
    TextSourceMap::new(
        text_source_segments(scalar_source_map, decoded, 0),
        text_length,
        source_end,
    )
}

fn text_source_segments(
    scalar_source_map: &ScalarSourceMap,
    decoded: Range<usize>,
    text_start: usize,
) -> Vec<TextSourceSegment> {
    scalar_source_map
        .segments_in_decoded_range(decoded.clone())
        .iter()
        .map(|segment| {
            let range = segment.decoded_range();
            let start = range.start.max(decoded.start);
            let end = range.end.min(decoded.end);
            let source = match segment.origin() {
                ScalarSourceSegmentOrigin::CopiedFromSource => {
                    let source_start = segment.source().start().to_usize();
                    Span::between_offsets_saturating(
                        source_start + start.saturating_sub(range.start),
                        source_start + end.saturating_sub(range.start),
                    )
                }
                ScalarSourceSegmentOrigin::EscapeSequence
                | ScalarSourceSegmentOrigin::LineBreaks => segment.source(),
            };
            TextSourceSegment {
                text_range: Span::between_offsets_saturating(
                    text_start + start.saturating_sub(decoded.start),
                    text_start + end.saturating_sub(decoded.start),
                ),
                source,
                origin: text_source_origin(segment.origin()),
            }
        })
        .collect()
}

fn text_source_origin(origin: ScalarSourceSegmentOrigin) -> TextSourceOrigin {
    match origin {
        ScalarSourceSegmentOrigin::CopiedFromSource => TextSourceOrigin::CopiedFromSource,
        ScalarSourceSegmentOrigin::EscapeSequence => TextSourceOrigin::EscapeSequence,
        ScalarSourceSegmentOrigin::LineBreaks => TextSourceOrigin::LineBreaks,
    }
}

pub(crate) fn delimited_expression(expression: &TemplateExpression<'_>) -> EmbeddedExpression {
    let source_map = text_source_map(
        expression.scalar_source_map(),
        expression.inner_decoded_range(),
        expression.inner_span.end(),
    );
    EmbeddedExpression {
        delimiters: ExpressionDelimiters::DollarDoubleBraces,
        delimited_span: expression.delimited_span,
        inner_span: expression.inner_span,
        text: expression.inner_text.to_owned(),
        expression: expression.expression.clone(),
        syntax_errors: expression.syntax_errors.clone(),
        source_map,
    }
}

/// The text that an expression of one string literal holds, read as an expression of its own. A
/// doubled quote in the literal is one quote in that text.
pub(crate) fn expression_in_a_string_literal(
    literal: &ExpressionStringLiteral<'_>,
) -> EmbeddedExpression {
    const QUOTE: &str = "'";
    const DOUBLED_QUOTE: &str = "''";
    let expression = &literal.expression;
    let scalar_source_map = expression.scalar_source_map();
    let inner_start = expression.inner_decoded_range().start;
    let literal_span = expression.expression.span;
    let content_in_expression = literal_span.start().to_usize() + QUOTE.len()
        ..literal_span.end().to_usize().saturating_sub(QUOTE.len());
    let content =
        inner_start + content_in_expression.start..inner_start + content_in_expression.end;
    let mut segments = Vec::new();
    let mut decoded_offset = content.start;
    let mut text_offset = 0;
    let written = expression
        .inner_text
        .get(content_in_expression)
        .unwrap_or_default();
    for (position, run) in written.split(DOUBLED_QUOTE).enumerate() {
        if position > 0 {
            let doubled_quote = decoded_offset..decoded_offset + DOUBLED_QUOTE.len();
            decoded_offset = doubled_quote.end;
            segments.push(TextSourceSegment {
                text_range: Span::between_offsets_saturating(
                    text_offset,
                    text_offset + QUOTE.len(),
                ),
                source: scalar_source_map
                    .source_span_of_decoded_range(doubled_quote)
                    .unwrap_or(expression.inner_span),
                origin: TextSourceOrigin::EscapeSequence,
            });
            text_offset += QUOTE.len();
        }
        let copied = decoded_offset..decoded_offset + run.len();
        decoded_offset = copied.end;
        segments.extend(text_source_segments(scalar_source_map, copied, text_offset));
        text_offset += run.len();
    }
    let inner_span = scalar_source_map
        .source_span_of_decoded_range(content)
        .unwrap_or(expression.inner_span);
    let parsed = parse_expression(&literal.value);
    EmbeddedExpression {
        delimiters: ExpressionDelimiters::StringLiteralInDollarDoubleBraces,
        delimited_span: expression.delimited_span,
        inner_span,
        text: literal.value.clone(),
        expression: parsed.expression,
        syntax_errors: parsed.errors,
        source_map: TextSourceMap::new(
            segments,
            ByteOffset::from_usize_saturating(literal.value.len()),
            inner_span.end(),
        ),
    }
}

pub(crate) fn implicit_expression(node: &TemplateNode<'_>, text: String) -> EmbeddedExpression {
    let scalar = node.yaml.as_scalar();
    let parsed = parse_expression(&text);
    EmbeddedExpression {
        delimiters: ExpressionDelimiters::Implicit,
        delimited_span: node.span,
        inner_span: scalar.map_or(node.span, |scalar| scalar.content_span),
        text,
        expression: parsed.expression,
        syntax_errors: parsed.errors,
        source_map: scalar.map(text_source_map_of_scalar).unwrap_or_default(),
    }
}

pub(crate) fn interpolated_text(
    node: &TemplateNode<'_>,
    interpolated: &InterpolatedString<'_>,
) -> InterpolatedText {
    InterpolatedText {
        span: node.span,
        segments: interpolated
            .segments
            .iter()
            .map(|segment| match segment {
                InterpolationSegment::Text(text) => InterpolatedSegment::Text(Spanned {
                    value: text.text.to_owned(),
                    span: text.span,
                    text_span: None,
                }),
                InterpolationSegment::Expression(expression) => {
                    InterpolatedSegment::Expression(delimited_expression(expression))
                }
            })
            .collect(),
    }
}

pub(crate) fn literal_text(literal: &LiteralScalar<'_>) -> String {
    match literal.core_schema_kind {
        CoreSchemaScalarKind::Null => String::new(),
        CoreSchemaScalarKind::Boolean => literal.value.to_ascii_lowercase(),
        CoreSchemaScalarKind::Integer
        | CoreSchemaScalarKind::FloatingPoint
        | CoreSchemaScalarKind::String => literal.value.to_owned(),
    }
}

pub(crate) fn literal_scalar_value(literal: &LiteralScalar<'_>) -> ScalarValue {
    match literal.core_schema_kind {
        CoreSchemaScalarKind::Null => ScalarValue::Null,
        CoreSchemaScalarKind::Boolean => {
            ScalarValue::Boolean(literal.value.eq_ignore_ascii_case("true"))
        }
        CoreSchemaScalarKind::Integer | CoreSchemaScalarKind::FloatingPoint => {
            ScalarValue::Number(number_of(literal.value))
        }
        CoreSchemaScalarKind::String => ScalarValue::String(literal.value.to_owned()),
    }
}

pub(crate) fn number_of(core_schema_number: &str) -> f64 {
    let unsigned = core_schema_number.trim_start_matches(['+', '-']);
    let magnitude = match unsigned {
        ".inf" | ".Inf" | ".INF" => f64::INFINITY,
        ".nan" | ".NaN" | ".NAN" => f64::NAN,
        _ => match (unsigned.strip_prefix("0x"), unsigned.strip_prefix("0o")) {
            (Some(hexadecimal), _) => digits_in_radix(hexadecimal, 16),
            (_, Some(octal)) => digits_in_radix(octal, 8),
            (None, None) => unsigned.parse::<f64>().unwrap_or(f64::NAN),
        },
    };
    if core_schema_number.starts_with('-') {
        -magnitude
    } else {
        magnitude
    }
}

fn digits_in_radix(digits: &str, radix: u32) -> f64 {
    digits.chars().fold(0.0, |value: f64, character| {
        value * f64::from(radix) + f64::from(character.to_digit(radix).unwrap_or(0))
    })
}
