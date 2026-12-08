use crate::template_scanner::{TemplateExpressionLocation, scan_template_expressions};

fn slice(text: &str, span: actionlint_source_text::Span) -> &str {
    &text[span.start().to_usize()..span.end().to_usize()]
}

fn delimited_and_inner<'text>(
    text: &'text str,
    locations: &[TemplateExpressionLocation],
) -> Vec<(&'text str, &'text str)> {
    locations
        .iter()
        .map(|location| {
            (
                slice(text, location.delimited_span),
                slice(text, location.inner_span),
            )
        })
        .collect()
}

#[test]
fn text_without_expressions_has_no_locations() {
    let scan = scan_template_expressions("echo hello }} {{");
    assert_eq!(scan.terminated_expressions, []);
    assert_eq!(scan.unterminated_expression, None);
}

#[test]
fn every_expression_is_found_with_its_inner_text() {
    let text = "echo ${{ github.ref }}-${{matrix.os}}${{}} done";
    let scan = scan_template_expressions(text);
    assert_eq!(
        delimited_and_inner(text, &scan.terminated_expressions),
        [
            ("${{ github.ref }}", " github.ref "),
            ("${{matrix.os}}", "matrix.os"),
            ("${{}}", ""),
        ]
    );
    assert_eq!(scan.unterminated_expression, None);
}

#[test]
fn closing_braces_inside_single_quoted_strings_do_not_end_the_expression() {
    let text = "a ${{ '}}' }} b ${{ 'it''s }}' == x }} c ${{ format('{0}}', y) }}";
    let scan = scan_template_expressions(text);
    assert_eq!(
        delimited_and_inner(text, &scan.terminated_expressions),
        [
            ("${{ '}}' }}", " '}}' "),
            ("${{ 'it''s }}' == x }}", " 'it''s }}' == x "),
            ("${{ format('{0}}', y) }}", " format('{0}}', y) "),
        ]
    );
}

#[test]
fn double_quotes_and_nested_openings_are_ordinary_characters() {
    let text = "${{ \"}}\" }} ${{ ${{ x }}";
    let scan = scan_template_expressions(text);
    assert_eq!(
        delimited_and_inner(text, &scan.terminated_expressions),
        [("${{ \"}}", " \""), ("${{ ${{ x }}", " ${{ x ")]
    );
}

#[test]
fn three_closing_braces_end_at_the_first_pair() {
    let text = "${{ x }}}";
    let scan = scan_template_expressions(text);
    assert_eq!(
        delimited_and_inner(text, &scan.terminated_expressions),
        [("${{ x }}", " x ")]
    );
}

#[test]
fn an_unterminated_expression_is_reported_with_the_rest_of_the_text() {
    let text = "ok ${{ a }} then ${{ github.ref\n";
    let scan = scan_template_expressions(text);
    assert_eq!(
        delimited_and_inner(text, &scan.terminated_expressions),
        [("${{ a }}", " a ")]
    );
    let unterminated = scan.unterminated_expression.unwrap();
    assert_eq!(slice(text, unterminated.opening_delimiter_span), "${{");
    assert_eq!(slice(text, unterminated.inner_span), " github.ref\n");
}

#[test]
fn an_unclosed_string_literal_hides_the_closing_braces() {
    let text = "${{ 'abc }}";
    let scan = scan_template_expressions(text);
    assert_eq!(scan.terminated_expressions, []);
    let unterminated = scan.unterminated_expression.unwrap();
    assert_eq!(slice(text, unterminated.inner_span), " 'abc }}");
    assert_eq!(slice(text, unterminated.opening_delimiter_span), "${{");
}

#[test]
fn spans_are_byte_offsets() {
    let text = "café ${{ 'é🙂' }}";
    let scan = scan_template_expressions(text);
    let location = scan.terminated_expressions[0];
    assert_eq!(location.delimited_span.start().to_usize(), 6);
    assert_eq!(location.inner_span.start().to_usize(), 9);
    assert_eq!(location.delimited_span.end().to_usize(), text.len());
}
