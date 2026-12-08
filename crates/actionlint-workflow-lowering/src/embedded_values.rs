use std::ops::Range;

use actionlint_expression_syntax::parse_expression;
use actionlint_source_text::{ByteOffset, Span};
use actionlint_template_tree::{
    InterpolatedString, InterpolationSegment, LiteralScalar, TemplateExpression, TemplateNode,
};
use actionlint_workflow_model::{
    EmbeddedExpression, ExpressionDelimiters, InterpolatedSegment, InterpolatedText, ScalarValue,
    Spanned, TextSourceMap, TextSourceOrigin, TextSourceSegment,
};
use actionlint_yaml_syntax::{CoreSchemaScalarKind, ScalarNode, ScalarSourceSegmentOrigin};

fn byte_offset(offset: usize) -> ByteOffset {
    ByteOffset::from_usize(offset).unwrap_or(ByteOffset::new(u32::MAX))
}

fn span_between(start: usize, end: usize) -> Span {
    Span::empty_at(byte_offset(start)).cover(Span::empty_at(byte_offset(end)))
}

pub(crate) fn text_source_map(scalar: &ScalarNode, decoded: Range<usize>) -> TextSourceMap {
    let segments = scalar
        .source_map
        .segments()
        .iter()
        .filter(|segment| {
            let range = segment.decoded_range();
            range.start < decoded.end && decoded.start < range.end
        })
        .map(|segment| {
            let range = segment.decoded_range();
            let start = range.start.max(decoded.start);
            let end = range.end.min(decoded.end);
            let source = match segment.origin() {
                ScalarSourceSegmentOrigin::CopiedFromSource => {
                    let source_start = segment.source().start().to_usize();
                    span_between(
                        source_start + start.saturating_sub(range.start),
                        source_start + end.saturating_sub(range.start),
                    )
                }
                ScalarSourceSegmentOrigin::EscapeSequence
                | ScalarSourceSegmentOrigin::LineBreaks => segment.source(),
            };
            TextSourceSegment {
                text_range: span_between(
                    start.saturating_sub(decoded.start),
                    end.saturating_sub(decoded.start),
                ),
                source,
                origin: text_source_origin(segment.origin()),
            }
        })
        .collect();
    let source_end = scalar
        .source_map
        .source_offset_of_decoded_offset(decoded.end)
        .unwrap_or(scalar.content_span.end());
    let text_length = byte_offset(decoded.len());
    TextSourceMap::new(segments, text_length, source_end)
}

fn text_source_origin(origin: ScalarSourceSegmentOrigin) -> TextSourceOrigin {
    match origin {
        ScalarSourceSegmentOrigin::CopiedFromSource => TextSourceOrigin::CopiedFromSource,
        ScalarSourceSegmentOrigin::EscapeSequence => TextSourceOrigin::EscapeSequence,
        ScalarSourceSegmentOrigin::LineBreaks => TextSourceOrigin::LineBreaks,
    }
}

fn offset_within(whole: &str, part: &str) -> usize {
    part.as_ptr().addr().wrapping_sub(whole.as_ptr().addr())
}

pub(crate) fn delimited_expression(
    node: &TemplateNode<'_>,
    expression: &TemplateExpression<'_>,
) -> EmbeddedExpression {
    let source_map = node
        .yaml
        .as_scalar()
        .map(|scalar| {
            let start = offset_within(&scalar.value, expression.inner_text);
            text_source_map(
                scalar,
                start..start.saturating_add(expression.inner_text.len()),
            )
        })
        .unwrap_or_default();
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
        source_map: scalar
            .map(|scalar| text_source_map(scalar, 0..scalar.value.len()))
            .unwrap_or_default(),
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
                }),
                InterpolationSegment::Expression(expression) => {
                    InterpolatedSegment::Expression(delimited_expression(node, expression))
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
