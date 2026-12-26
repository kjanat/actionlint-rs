use std::ops::Range;

use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::RUNNER_EXPRESSION_LENGTH_LIMIT;
use actionlint_github_actions_expressions::syntax::runner_expression_length;
use actionlint_github_actions_expressions::syntax::scan_template_expressions;
use actionlint_source_text::Span;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::ScalarNode;
use actionlint_yaml_syntax::ScalarStyle;
use actionlint_yaml_syntax::Tag;
use actionlint_yaml_syntax::TagNotation;
use actionlint_yaml_syntax::classify_plain_scalar;

use crate::template_tree::template_problems::TemplateProblem;
use crate::template_tree::template_problems::TemplateProblemKind;
use crate::template_tree::template_scalar::ExpressionStringLiteral;
use crate::template_tree::template_scalar::InsertDirective;
use crate::template_tree::template_scalar::InterpolatedString;
use crate::template_tree::template_scalar::InterpolationSegment;
use crate::template_tree::template_scalar::LiteralScalar;
use crate::template_tree::template_scalar::TemplateExpression;
use crate::template_tree::template_scalar::TemplateScalar;
use crate::template_tree::template_scalar::TextSegment;
use crate::template_tree::template_scalar::source_span_or;

const STRING_TAG: &str = "tag:yaml.org,2002:str";
const INSERT_DIRECTIVE: &str = "insert";

enum ScalarTyping {
    Typed(CoreSchemaScalarKind),
    Rejected(TemplateProblem),
}

pub(crate) fn read_scalar<'yaml>(
    scalar: &'yaml ScalarNode,
    tag: Option<&Tag>,
    node_span: Span,
    problems: &mut Vec<TemplateProblem>,
) -> TemplateScalar<'yaml> {
    let literal = |core_schema_kind| {
        TemplateScalar::Literal(LiteralScalar {
            value: &scalar.value,
            style: scalar.style,
            core_schema_kind,
        })
    };
    match scalar_typing(scalar, tag, node_span) {
        ScalarTyping::Rejected(problem) => {
            problems.push(problem);
            literal(CoreSchemaScalarKind::String)
        }
        ScalarTyping::Typed(CoreSchemaScalarKind::String) => match read_string_template(scalar) {
            Ok(Some(template)) => template,
            Ok(None) => literal(CoreSchemaScalarKind::String),
            Err(problem) => {
                problems.push(problem);
                literal(CoreSchemaScalarKind::String)
            }
        },
        ScalarTyping::Typed(kind) => literal(kind),
    }
}

/// Tag rules follow the scalar reader of the runner.
///
/// - [`YamlObjectReader.cs`, lines 35 to 112][scalar-tags]
///
/// [scalar-tags]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs#L35-L112
fn scalar_typing(scalar: &ScalarNode, tag: Option<&Tag>, node_span: Span) -> ScalarTyping {
    let Some(tag) = tag else {
        return ScalarTyping::Typed(match scalar.style {
            ScalarStyle::Plain => classify_plain_scalar(&scalar.value),
            ScalarStyle::SingleQuoted
            | ScalarStyle::DoubleQuoted
            | ScalarStyle::Literal(_)
            | ScalarStyle::Folded(_) => CoreSchemaScalarKind::String,
        });
    };
    // GitHub runs a workflow with `run: ! echo ran`.
    if tag.resolved.as_deref() == Some(STRING_TAG) || tag.notation == TagNotation::NonSpecific {
        return ScalarTyping::Typed(CoreSchemaScalarKind::String);
    }
    if scalar.style != ScalarStyle::Plain {
        return ScalarTyping::Rejected(TemplateProblem {
            span: tag.span,
            kind: TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: scalar.style,
            },
        });
    }
    let Some(tag_kind) = tag.resolved.as_deref().and_then(core_schema_kind_of_tag) else {
        return ScalarTyping::Rejected(TemplateProblem {
            span: tag.span,
            kind: TemplateProblemKind::UnsupportedScalarTag {
                resolved_tag: tag.resolved.clone(),
            },
        });
    };
    if value_matches_tag(&scalar.value, tag_kind) {
        ScalarTyping::Typed(tag_kind)
    } else {
        ScalarTyping::Rejected(TemplateProblem {
            span: node_span,
            kind: TemplateProblemKind::ScalarValueDoesNotMatchTag { tag_kind },
        })
    }
}

fn core_schema_kind_of_tag(resolved: &str) -> Option<CoreSchemaScalarKind> {
    match resolved {
        "tag:yaml.org,2002:bool" => Some(CoreSchemaScalarKind::Boolean),
        "tag:yaml.org,2002:float" => Some(CoreSchemaScalarKind::FloatingPoint),
        "tag:yaml.org,2002:int" => Some(CoreSchemaScalarKind::Integer),
        "tag:yaml.org,2002:null" => Some(CoreSchemaScalarKind::Null),
        _ => None,
    }
}

fn value_matches_tag(value: &str, tag_kind: CoreSchemaScalarKind) -> bool {
    let value_kind = classify_plain_scalar(value);
    match tag_kind {
        CoreSchemaScalarKind::FloatingPoint => {
            value_kind == CoreSchemaScalarKind::FloatingPoint
                || (value_kind == CoreSchemaScalarKind::Integer
                    && !value.starts_with("0x")
                    && !value.starts_with("0o"))
        }
        CoreSchemaScalarKind::Null
        | CoreSchemaScalarKind::Boolean
        | CoreSchemaScalarKind::Integer
        | CoreSchemaScalarKind::String => value_kind == tag_kind,
    }
}

/// Segmentation follows `ParseScalar` in the runner.
///
/// - [`DTObjectTemplating` `TemplateReader.cs`, lines 484 to 620][parse-scalar]
///
/// [parse-scalar]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTObjectTemplating/ObjectTemplating/TemplateReader.cs#L484-L620
fn read_string_template<'yaml>(
    scalar: &'yaml ScalarNode,
) -> Result<Option<TemplateScalar<'yaml>>, TemplateProblem> {
    let value = scalar.value.as_str();
    let scan = scan_template_expressions(value);
    let fallback_span = scalar.content_span;
    let source_map = &scalar.source_map;
    let mut segments = Vec::new();
    let mut text_start = 0;
    for location in &scan.terminated_expressions {
        let delimited =
            location.delimited_span.start().to_usize()..location.delimited_span.end().to_usize();
        let inner = location.inner_span.start().to_usize()..location.inner_span.end().to_usize();
        let inner_text = value.get(inner.clone()).unwrap_or_default();
        if let Some(parameter_count) = insert_directive_parameter_count(inner_text) {
            let delimited_span = source_span_or(source_map, delimited.clone(), fallback_span);
            if parameter_count != 0 {
                return Err(TemplateProblem {
                    span: delimited_span,
                    kind: TemplateProblemKind::InsertDirectiveWithParameters { parameter_count },
                });
            }
            if delimited.start != 0 || delimited.end != value.len() {
                return Err(TemplateProblem {
                    span: delimited_span,
                    kind: TemplateProblemKind::InsertDirectiveWithSurroundingText,
                });
            }
            return Ok(Some(TemplateScalar::InsertDirective(InsertDirective {
                delimited_span,
                inner_span: source_span_or(source_map, inner, fallback_span),
            })));
        }
        if text_start < delimited.start {
            segments.push(text_segment(scalar, text_start..delimited.start));
        }
        text_start = delimited.end;
        segments.push(InterpolationSegment::Expression(TemplateExpression::new(
            source_map,
            value,
            delimited,
            inner,
            fallback_span,
        )));
    }
    if let Some(unterminated) = scan.unterminated_expression {
        let opening = unterminated.opening_delimiter_span;
        return Err(TemplateProblem {
            span: source_span_or(
                source_map,
                opening.start().to_usize()..value.len(),
                fallback_span,
            ),
            kind: TemplateProblemKind::UnterminatedExpression {
                opening_delimiter_span: source_span_or(
                    source_map,
                    opening.start().to_usize()..opening.end().to_usize(),
                    fallback_span,
                ),
            },
        });
    }
    if segments.is_empty() {
        return Ok(None);
    }
    if text_start < value.len() {
        segments.push(text_segment(scalar, text_start..value.len()));
    }
    Ok(Some(template_of_segments(segments)))
}

fn template_of_segments(segments: Vec<InterpolationSegment<'_>>) -> TemplateScalar<'_> {
    let mut remaining = segments.into_iter();
    match (remaining.next(), remaining.next()) {
        (Some(InterpolationSegment::Expression(expression)), None) => {
            whole_value_expression(expression)
        }
        (first, second) => TemplateScalar::Interpolated(InterpolatedString {
            segments: first.into_iter().chain(second).chain(remaining).collect(),
        }),
    }
}

pub(crate) fn without_whitespace_at_the_ends<'yaml>(
    interpolated: &InterpolatedString<'yaml>,
) -> TemplateScalar<'yaml> {
    let is_whitespace = |segment: &InterpolationSegment<'yaml>| match segment {
        InterpolationSegment::Text(text) => text.text.trim().is_empty(),
        InterpolationSegment::Expression(_) => false,
    };
    let mut segments = interpolated.segments.as_slice();
    if let [first, rest @ ..] = segments
        && is_whitespace(first)
    {
        segments = rest;
    }
    if let [rest @ .., last] = segments
        && is_whitespace(last)
    {
        segments = rest;
    }
    template_of_segments(segments.to_vec())
}

/// The runner reads a whole value that is one string literal expression, such as
/// `${{ 'max' }}`, as the string it holds: [`TemplateReader.cs`, line 586][reader]. It parses
/// the expression first and rejects one longer than [`RUNNER_EXPRESSION_LENGTH_LIMIT`]:
/// [`TemplateReader.cs`, line 542][parse].
///
/// [reader]: https://github.com/actions/runner/blob/4f3a1023d8715cf4e18d94a16429ba99901182ac/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L586
/// [parse]: https://github.com/actions/runner/blob/4f3a1023d8715cf4e18d94a16429ba99901182ac/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L542
fn whole_value_expression(expression: TemplateExpression<'_>) -> TemplateScalar<'_> {
    match &expression.expression.kind {
        ExpressionKind::StringLiteral(value)
            if expression.syntax_errors.is_empty()
                && runner_expression_length(expression.inner_text)
                    <= RUNNER_EXPRESSION_LENGTH_LIMIT =>
        {
            let value = value.clone();
            TemplateScalar::ExpressionStringLiteral(ExpressionStringLiteral { expression, value })
        }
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
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => TemplateScalar::SingleExpression(expression),
    }
}

fn text_segment<'yaml>(
    scalar: &'yaml ScalarNode,
    decoded: Range<usize>,
) -> InterpolationSegment<'yaml> {
    InterpolationSegment::Text(TextSegment {
        text: scalar.value.get(decoded.clone()).unwrap_or_default(),
        span: source_span_or(&scalar.source_map, decoded, scalar.content_span),
    })
}

/// Directive matching follows `MatchesDirective` in the runner.
///
/// - [`DTObjectTemplating` `TemplateReader.cs`, lines 677 to 736][matches-directive]
///
/// [matches-directive]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTObjectTemplating/ObjectTemplating/TemplateReader.cs#L677-L736
fn insert_directive_parameter_count(inner_text: &str) -> Option<usize> {
    let trimmed = inner_text.trim();
    let rest = trimmed.strip_prefix(INSERT_DIRECTIVE)?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut parameter_count = 0;
    let mut inside_parameter = false;
    let mut inside_string = false;
    let mut parenthesis_depth: i64 = 0;
    for character in rest.chars() {
        if character.is_whitespace() && !inside_string && parenthesis_depth == 0 {
            inside_parameter = false;
            continue;
        }
        if !inside_parameter {
            inside_parameter = true;
            parameter_count += 1;
        }
        match character {
            '\'' => inside_string = !inside_string,
            '(' if !inside_string => parenthesis_depth += 1,
            ')' if !inside_string => parenthesis_depth -= 1,
            _ => {}
        }
    }
    Some(parameter_count)
}
