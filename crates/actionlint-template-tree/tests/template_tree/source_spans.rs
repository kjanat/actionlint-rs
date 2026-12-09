use actionlint_expression_syntax::SyntaxErrorKind;
use actionlint_template_tree::{InterpolationSegment, TemplateScalar};
use indoc::indoc;

use crate::common::{Fixture, only_expression, scalar, source_of_expression_part, span_of, value};

#[test]
fn plain_scalar_expression_spans_slice_to_the_delimiters_and_inner_text() {
    let fixture = Fixture::new("run: echo ${{ github.event.issue.title }} done\n");
    let tree = fixture.tree();
    let run = value(&tree.root, "run");
    let expression = only_expression(run);
    assert_eq!(
        fixture.slice(expression.delimited_span),
        "${{ github.event.issue.title }}"
    );
    assert_eq!(
        fixture.slice(expression.inner_span),
        " github.event.issue.title "
    );
    assert_eq!(
        source_of_expression_part(&fixture, expression, "issue"),
        "issue"
    );
    assert!(expression.syntax_errors.is_empty());
    let TemplateScalar::Interpolated(interpolated) = scalar(run) else {
        panic!("{run:?}");
    };
    let texts: Vec<_> = interpolated
        .segments
        .iter()
        .filter_map(|segment| match segment {
            InterpolationSegment::Text(text) => Some((text.text, fixture.slice(text.span))),
            InterpolationSegment::Expression(_) => None,
        })
        .collect();
    assert_eq!(texts, [("echo ", "echo "), (" done", " done")]);
}

#[test]
fn single_quoted_escapes_map_to_their_covering_source_bytes() {
    let fixture = Fixture::new("run: 'it''s ${{ format(''{0}'', x.y) }}'\n");
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    assert_eq!(expression.inner_text, " format('{0}', x.y) ");
    assert_eq!(
        fixture.slice(expression.delimited_span),
        "${{ format(''{0}'', x.y) }}"
    );
    assert_eq!(
        source_of_expression_part(&fixture, expression, "'{0}'"),
        "''{0}''"
    );
    assert_eq!(
        source_of_expression_part(&fixture, expression, "x.y"),
        "x.y"
    );
}

#[test]
fn double_quoted_escapes_map_to_their_covering_source_bytes() {
    let fixture = Fixture::new("run: \"a\\tb ${{ format('\\u0041{0}', github.ref) }}\"\n");
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    assert_eq!(expression.inner_text, " format('A{0}', github.ref) ");
    assert_eq!(
        fixture.slice(expression.delimited_span),
        "${{ format('\\u0041{0}', github.ref) }}"
    );
    assert_eq!(
        source_of_expression_part(&fixture, expression, "A"),
        "\\u0041"
    );
    assert_eq!(
        source_of_expression_part(&fixture, expression, "'A{0}'"),
        "'\\u0041{0}'"
    );
    assert_eq!(
        source_of_expression_part(&fixture, expression, "github.ref"),
        "github.ref"
    );
}

#[test]
fn literal_block_scalar_expression_spans_point_into_the_block() {
    let fixture = Fixture::new(indoc! {r#"
        run: |
          echo start
          echo ${{ matrix.os }}
        next: x
    "#});
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    assert_eq!(fixture.slice(expression.delimited_span), "${{ matrix.os }}");
    assert_eq!(source_of_expression_part(&fixture, expression, "os"), "os");
    assert_eq!(
        expression.delimited_span,
        span_of(fixture.source.text(), "${{ matrix.os }}")
    );
}

#[test]
fn folded_block_scalar_line_breaks_map_to_the_covering_source_text() {
    let fixture = Fixture::new(indoc! {r#"
        run: >
          echo ${{ github.ref ==
          'x' }}
    "#});
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    assert_eq!(expression.inner_text, " github.ref == 'x' ");
    assert_eq!(
        fixture.slice(expression.delimited_span),
        indoc! {r#"
            ${{ github.ref ==
              'x' }}"#}
    );
    assert_eq!(
        source_of_expression_part(&fixture, expression, "'x'"),
        "'x'"
    );
    assert_eq!(
        source_of_expression_part(&fixture, expression, "== 'x'"),
        indoc! {r#"
            ==
              'x'"#}
    );
}

#[test]
fn syntax_errors_are_kept_on_the_expression_and_translate_to_source() {
    let fixture = Fixture::new("if: \"${{ a == \\u0040 }}\"\n");
    let tree = fixture.tree();
    let condition = value(&tree.root, "if");
    assert!(condition.is_single_expression());
    let expression = only_expression(condition);
    let error = &expression.syntax_errors[0];
    assert_eq!(
        error.kind,
        SyntaxErrorKind::UnexpectedCharacterInExpression { found: '@' }
    );
    assert_eq!(
        fixture.slice(expression.source_span_of(error.span).unwrap()),
        "\\u0040"
    );
}

#[test]
fn spans_outside_the_expression_text_have_no_source_span() {
    let fixture = Fixture::new("run: ${{ a }}\n");
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    assert_eq!(expression.source_span_of(span_of("0123456789", "9")), None);
    assert_eq!(
        fixture.slice(expression.source_span_of(span_of(" a ", " a ")).unwrap()),
        " a "
    );
}

#[test]
fn inner_decoded_range_indexes_the_decoded_scalar_value_and_maps_to_source() {
    let fixture = Fixture::new("run: \"a\\tb ${{ format('\\u0041{0}', github.ref) }}\"\n");
    let tree = fixture.tree();
    let run = value(&tree.root, "run");
    let expression = only_expression(run);
    let decoded_value = &run.yaml.as_scalar().unwrap().value;
    assert_eq!(
        &decoded_value[expression.inner_decoded_range()],
        expression.inner_text
    );
    let inner_source_span = expression
        .scalar_source_map()
        .source_span_of_decoded_range(expression.inner_decoded_range())
        .unwrap();
    assert_eq!(inner_source_span, expression.inner_span);
    assert_eq!(
        fixture.slice(inner_source_span),
        " format('\\u0041{0}', github.ref) "
    );
}

#[test]
fn template_document_links_to_the_yaml_document_it_was_read_from() {
    let fixture = Fixture::new("run: x\n");
    let tree = fixture.tree();
    assert!(std::ptr::eq(tree.yaml_document, fixture.document()));
}
