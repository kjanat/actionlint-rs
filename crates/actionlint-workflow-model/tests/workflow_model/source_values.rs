use actionlint_expression_syntax::parse_expression;
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{
    EmbeddedExpression, ExpressionDelimiters, InterpolatedText, Spanned, Templated, TextSourceMap,
    TextSourceOrigin, TextSourceSegment,
};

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
    });
    assert_eq!(literal.span(), span(1, 2));
    assert_eq!(literal.literal(), Some(&3));
    let single: Templated<i32> = Templated::SingleExpression(Box::new(expression()));
    assert_eq!(single.span(), span(20, 37));
    assert_eq!(single.literal(), None);
    let interpolated: Templated<i32> = Templated::Interpolated(InterpolatedText {
        span: span(5, 40),
        segments: Vec::new(),
    });
    assert_eq!(interpolated.span(), span(5, 40));
    assert_eq!(interpolated.literal(), None);
}

#[test]
fn an_embedded_expression_maps_its_own_spans_to_the_source() {
    let expression = expression();
    assert_eq!(expression.source_span_of(span(1, 7)), Some(span(24, 30)));
}
