use crate::syntax::template_scanner::TemplateExpressionLocation;
use crate::syntax::template_scanner::scan_template_expressions;

fn slice(text: &str, span: actionlint_diagnostics::source_text::Span) -> &str {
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
    similar_asserts::assert_eq!(actual: scan.terminated_expressions, expected: []);
    similar_asserts::assert_eq!(actual: scan.unterminated_expression, expected: None);
}

#[test]
fn every_expression_is_found_with_its_inner_text() {
    let text = "echo ${{ github.ref }}-${{matrix.os}}${{}} done";
    let scan = scan_template_expressions(text);
    similar_asserts::assert_eq!(
        actual: delimited_and_inner(text, &scan.terminated_expressions),
        expected: [
            ("${{ github.ref }}", " github.ref "),
            ("${{matrix.os}}", "matrix.os"),
            ("${{}}", ""),
        ]
    );
    similar_asserts::assert_eq!(actual: scan.unterminated_expression, expected: None);
}

#[test]
fn closing_braces_inside_single_quoted_strings_do_not_end_the_expression() {
    let text = "a ${{ '}}' }} b ${{ 'it''s }}' == x }} c ${{ format('{0}}', y) }}";
    let scan = scan_template_expressions(text);
    similar_asserts::assert_eq!(
        actual: delimited_and_inner(text, &scan.terminated_expressions),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: delimited_and_inner(text, &scan.terminated_expressions),
        expected: [("${{ \"}}", " \""), ("${{ ${{ x }}", " ${{ x ")]
    );
}

#[test]
fn three_closing_braces_end_at_the_first_pair() {
    let text = "${{ x }}}";
    let scan = scan_template_expressions(text);
    similar_asserts::assert_eq!(
        actual: delimited_and_inner(text, &scan.terminated_expressions),
        expected: [("${{ x }}", " x ")]
    );
}

#[test]
fn an_unterminated_expression_is_reported_with_the_rest_of_the_text() {
    let text = "ok ${{ a }} then ${{ github.ref\n";
    let scan = scan_template_expressions(text);
    similar_asserts::assert_eq!(
        actual: delimited_and_inner(text, &scan.terminated_expressions),
        expected: [("${{ a }}", " a ")]
    );
    let unterminated = scan.unterminated_expression.unwrap();
    similar_asserts::assert_eq!(actual: slice(text, unterminated.opening_delimiter_span), expected: "${{");
    similar_asserts::assert_eq!(actual: slice(text, unterminated.inner_span), expected: " github.ref\n");
}

#[test]
fn an_unclosed_string_literal_hides_the_closing_braces() {
    let text = "${{ 'abc }}";
    let scan = scan_template_expressions(text);
    similar_asserts::assert_eq!(actual: scan.terminated_expressions, expected: []);
    let unterminated = scan.unterminated_expression.unwrap();
    similar_asserts::assert_eq!(actual: slice(text, unterminated.inner_span), expected: " 'abc }}");
    similar_asserts::assert_eq!(actual: slice(text, unterminated.opening_delimiter_span), expected: "${{");
}

#[test]
fn spans_are_byte_offsets() {
    let text = "café ${{ 'é🙂' }}";
    let scan = scan_template_expressions(text);
    let location = scan.terminated_expressions[0];
    similar_asserts::assert_eq!(actual: location.delimited_span.start().to_usize(), expected: 6);
    similar_asserts::assert_eq!(actual: location.inner_span.start().to_usize(), expected: 9);
    similar_asserts::assert_eq!(actual: location.delimited_span.end().to_usize(), expected: text.len());
}
