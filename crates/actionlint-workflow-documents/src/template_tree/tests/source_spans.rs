use crate::template_tree::InterpolationSegment;
use crate::template_tree::TemplateScalar;
use actionlint_github_actions_expressions::syntax::SyntaxErrorKind;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use indoc::indoc;

use crate::template_tree::tests::common::Fixture;
use crate::template_tree::tests::common::only_expression;
use crate::template_tree::tests::common::scalar;
use crate::template_tree::tests::common::source_of_expression_part;
use crate::template_tree::tests::common::span_of;
use crate::template_tree::tests::common::value;

#[test]
fn plain_scalar_expression_spans_slice_to_the_delimiters_and_inner_text() {
    let fixture = Fixture::new("run: echo ${{ github.event.issue.title }} done\n");
    let tree = fixture.tree();
    let run = value(&tree.root, "run");
    let expression = only_expression(run);
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.delimited_span),
        expected: "${{ github.event.issue.title }}"
    );
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.inner_span),
        expected: " github.event.issue.title "
    );
    similar_asserts::assert_eq!(
        actual: source_of_expression_part(&fixture, expression, "issue"),
        expected: "issue"
    );
    similar_asserts::assert_eq!(actual: expression.syntax_errors, expected: Vec::new());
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
    similar_asserts::assert_eq!(actual: texts, expected: [("echo ", "echo "), (" done", " done")]);
}

#[test]
fn single_quoted_escapes_map_to_their_covering_source_bytes() {
    let fixture = Fixture::new("run: 'it''s ${{ format(''{0}'', x.y) }}'\n");
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    similar_asserts::assert_eq!(actual: expression.inner_text, expected: " format('{0}', x.y) ");
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.delimited_span),
        expected: "${{ format(''{0}'', x.y) }}"
    );
    similar_asserts::assert_eq!(
        actual: source_of_expression_part(&fixture, expression, "'{0}'"),
        expected: "''{0}''"
    );
    similar_asserts::assert_eq!(
        actual: source_of_expression_part(&fixture, expression, "x.y"),
        expected: "x.y"
    );
}

#[test]
fn double_quoted_escapes_map_to_their_covering_source_bytes() {
    let fixture = Fixture::new("run: \"a\\tb ${{ format('\\u0041{0}', github.ref) }}\"\n");
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    similar_asserts::assert_eq!(actual: expression.inner_text, expected: " format('A{0}', github.ref) ");
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.delimited_span),
        expected: "${{ format('\\u0041{0}', github.ref) }}"
    );
    similar_asserts::assert_eq!(
        actual: source_of_expression_part(&fixture, expression, "A"),
        expected: "\\u0041"
    );
    similar_asserts::assert_eq!(
        actual: source_of_expression_part(&fixture, expression, "'A{0}'"),
        expected: "'\\u0041{0}'"
    );
    similar_asserts::assert_eq!(
        actual: source_of_expression_part(&fixture, expression, "github.ref"),
        expected: "github.ref"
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
    similar_asserts::assert_eq!(actual: fixture.slice(expression.delimited_span), expected: "${{ matrix.os }}");
    similar_asserts::assert_eq!(actual: source_of_expression_part(&fixture, expression, "os"), expected: "os");
    similar_asserts::assert_eq!(
        actual: expression.delimited_span,
        expected: span_of(fixture.source.text(), "${{ matrix.os }}")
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
    similar_asserts::assert_eq!(actual: expression.inner_text, expected: " github.ref == 'x' ");
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.delimited_span),
        expected: indoc! {r#"
            ${{ github.ref ==
              'x' }}"#}
    );
    similar_asserts::assert_eq!(
        actual: source_of_expression_part(&fixture, expression, "'x'"),
        expected: "'x'"
    );
    similar_asserts::assert_eq!(
        actual: source_of_expression_part(&fixture, expression, "== 'x'"),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(
        actual: error.kind,
        expected: SyntaxErrorKind::UnexpectedCharacterInExpression { found: '@' }
    );
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.source_span_of(error.span).unwrap()),
        expected: "\\u0040"
    );
}

#[test]
fn spans_outside_the_expression_text_have_no_source_span() {
    let fixture = Fixture::new("run: ${{ a }}\n");
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    similar_asserts::assert_eq!(actual: expression.source_span_of(span_of("0123456789", "9")), expected: None);
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.source_span_of(span_of(" a ", " a ")).unwrap()),
        expected: " a "
    );
}

#[test]
fn inner_decoded_range_indexes_the_decoded_scalar_value_and_maps_to_source() {
    let fixture = Fixture::new("run: \"a\\tb ${{ format('\\u0041{0}', github.ref) }}\"\n");
    let tree = fixture.tree();
    let run = value(&tree.root, "run");
    let expression = only_expression(run);
    let decoded_value = &run.yaml.as_scalar().unwrap().value;
    similar_asserts::assert_eq!(
        actual: expression.inner_text,
        expected: &decoded_value[expression.inner_decoded_range()]
    );
    let inner_source_span = expression
        .scalar_source_map()
        .source_span_of_decoded_range(expression.inner_decoded_range())
        .unwrap();
    similar_asserts::assert_eq!(actual: expression.inner_span, expected: inner_source_span);
    similar_asserts::assert_eq!(
        actual: fixture.slice(inner_source_span),
        expected: " format('\\u0041{0}', github.ref) "
    );
}

#[test]
fn template_document_links_to_the_yaml_document_it_was_read_from() {
    let fixture = Fixture::new("run: x\n");
    let tree = fixture.tree();
    assert!(std::ptr::eq(tree.yaml_document, fixture.document()));
}

#[test]
fn expression_spans_survive_a_byte_order_mark_and_carriage_return_line_feeds() {
    let fixture = Fixture::new(concat!("\u{FEFF}run: |\r\n", "  echo ${{ matrix.os }}\r\n",));
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    similar_asserts::assert_eq!(
        actual: (
            fixture.slice(expression.delimited_span),
            source_of_expression_part(&fixture, expression, "os")
        ),
        expected: ("${{ matrix.os }}", "os")
    );
    similar_asserts::assert_eq!(
        actual: expression.delimited_span,
        expected: span_of(fixture.source.text(), "${{ matrix.os }}")
    );
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_scalar_with_an_invalid_escape_still_reads_its_expression() {
    let fixture = Fixture::new("run: \"a\\q ${{ x }}\"\n");
    let yaml_problems: Vec<_> = fixture
        .stream
        .syntax_problems
        .iter()
        .map(|problem| problem.kind.clone())
        .collect();
    similar_asserts::assert_eq!(
        actual: yaml_problems,
        expected: [YamlSyntaxProblemKind::InvalidEscape {
            sequence: "\\q".to_owned()
        }]
    );
    let tree = fixture.tree();
    let expression = only_expression(value(&tree.root, "run"));
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.delimited_span),
        expected: "${{ x }}"
    );
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}
