use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::syntax::parse_expression;
use actionlint_workflow::model::EmbeddedExpression;
use actionlint_workflow::model::ExpressionDelimiters;
use actionlint_workflow::model::InterpolatedText;
use actionlint_workflow::model::Spanned;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model::TextSourceMap;
use actionlint_workflow::model::TextSourceOrigin;
use actionlint_workflow::model::TextSourceSegment;

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

fn expression() -> EmbeddedExpression {
    let parsed = parse_expression(" github.sha ");
    EmbeddedExpression {
        delimiters: ExpressionDelimiters::DollarDoubleBraces,
        delimited_span: span(20, 37),
        inner_span: span(23, 35),
        text: " github.sha ".to_owned(),
        expression: parsed.expression,
        syntax_errors: parsed.errors,
        source_map: TextSourceMap::new(
            vec![TextSourceSegment {
                text_range: span(0, 12),
                source: span(23, 35),
                origin: TextSourceOrigin::CopiedFromSource,
            }],
            ByteOffset::new(12),
            ByteOffset::new(35),
        ),
    }
}

#[test]
fn templated_values_report_their_span_and_literal() {
    let literal = Templated::Literal(Spanned {
        value: 3,
        span: span(1, 2),
        text_span: None,
    });
    similar_asserts::assert_eq!(actual: literal.span(), expected: span(1, 2));
    similar_asserts::assert_eq!(actual: literal.literal(), expected: Some(&3));
    let single: Templated<i32> = Templated::SingleExpression(Box::new(expression()));
    similar_asserts::assert_eq!(actual: single.span(), expected: span(20, 37));
    similar_asserts::assert_eq!(actual: single.literal(), expected: None);
    let interpolated: Templated<i32> = Templated::Interpolated(InterpolatedText {
        span: span(5, 40),
        segments: Vec::new(),
    });
    similar_asserts::assert_eq!(actual: interpolated.span(), expected: span(5, 40));
    similar_asserts::assert_eq!(actual: interpolated.literal(), expected: None);
}

#[test]
fn an_embedded_expression_maps_its_own_spans_to_the_source() {
    let expression = expression();
    similar_asserts::assert_eq!(actual: expression.source_span_of(span(1, 7)), expected: Some(span(24, 30)));
}
