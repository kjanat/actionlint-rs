use actionlint_expression_syntax::ExpressionKind;
use actionlint_template_tree::{InterpolationSegment, TemplateProblemKind, TemplateScalar};
use actionlint_yaml_syntax::{CoreSchemaScalarKind, ScalarStyle};
use indoc::indoc;

use crate::common::{Fixture, scalar, value};

#[derive(Debug, PartialEq, Eq)]
enum Shape {
    Literal(CoreSchemaScalarKind),
    SingleExpression,
    ExpressionStringLiteral(String),
    InsertDirective,
    Interpolated(Vec<String>),
}

fn shape_of(text: &str) -> Shape {
    let fixture = Fixture::new(&format!("field: {text}\n"));
    let tree = fixture.tree();
    match scalar(value(&tree.root, "field")) {
        TemplateScalar::Literal(literal) => Shape::Literal(literal.core_schema_kind),
        TemplateScalar::SingleExpression(_) => Shape::SingleExpression,
        TemplateScalar::ExpressionStringLiteral(literal) => {
            Shape::ExpressionStringLiteral(literal.value.clone())
        }
        TemplateScalar::InsertDirective(_) => Shape::InsertDirective,
        TemplateScalar::Interpolated(interpolated) => Shape::Interpolated(
            interpolated
                .segments
                .iter()
                .map(|segment| match segment {
                    InterpolationSegment::Text(text) => text.text.to_owned(),
                    InterpolationSegment::Expression(expression) => {
                        format!("<{}>", expression.inner_text)
                    }
                })
                .collect(),
        ),
    }
}

fn interpolated(parts: &[&str]) -> Shape {
    Shape::Interpolated(parts.iter().map(|part| (*part).to_owned()).collect())
}

#[test]
fn whitespace_outside_the_delimiters_is_text_as_in_the_runner() {
    assert_eq!(
        shape_of("  ${{ '' }}   "),
        Shape::ExpressionStringLiteral(String::new())
    );
    assert_eq!(
        shape_of("\"  ${{ '' }}  \""),
        interpolated(&["  ", "< '' >", "  "])
    );
    assert_eq!(
        shape_of(indoc! {r#"
            |
                  ${{ '' }}"#}),
        interpolated(&["< '' >", "\n"])
    );
    assert_eq!(
        shape_of(indoc! {r#"
            |-
                  ${{ fromJSON('{}') }}"#}),
        Shape::SingleExpression
    );
    assert_eq!(
        shape_of("  ${{ fromJSON('{}') }}   "),
        Shape::SingleExpression
    );
    assert_eq!(
        shape_of("\" ${{ fromJSON('{}') }} \""),
        interpolated(&[" ", "< fromJSON('{}') >", " "])
    );
    assert_eq!(
        shape_of(indoc! {r#"
            |
                  ${{ fromJSON('{}') }}"#}),
        interpolated(&["< fromJSON('{}') >", "\n"])
    );
}

#[test]
fn a_whole_value_string_literal_expression_reads_as_its_string() {
    assert_eq!(
        shape_of("${{ './action' }}"),
        Shape::ExpressionStringLiteral("./action".to_owned())
    );
    assert_eq!(
        shape_of("\"  ${{ './action' }}  \""),
        interpolated(&["  ", "< './action' >", "  "])
    );
    assert_eq!(
        shape_of(indoc! {r#"
            |-
                      ${{ './action' }}"#}),
        Shape::ExpressionStringLiteral("./action".to_owned())
    );
    assert_eq!(
        shape_of("${{ 'it''s' }}"),
        Shape::ExpressionStringLiteral("it's".to_owned())
    );
    assert_eq!(shape_of("${{ ('grouped') }}"), Shape::SingleExpression);
    assert_eq!(shape_of("${{ 'a' b }}"), Shape::SingleExpression);
    assert_eq!(
        shape_of("${{ 'unfinished }}"),
        Shape::Literal(CoreSchemaScalarKind::String)
    );
}

#[test]
fn several_expressions_and_text_keep_their_order() {
    assert_eq!(
        shape_of("a ${{ x }}${{ y }} b"),
        interpolated(&["a ", "< x >", "< y >", " b"])
    );
    assert_eq!(
        shape_of("${{ x }}-${{ y }}"),
        interpolated(&["< x >", "-", "< y >"])
    );
}

#[test]
fn values_without_an_opening_delimiter_are_literals_with_core_schema_kinds() {
    assert_eq!(
        shape_of("hello }} {{"),
        Shape::Literal(CoreSchemaScalarKind::String)
    );
    assert_eq!(shape_of("3"), Shape::Literal(CoreSchemaScalarKind::Integer));
    assert_eq!(
        shape_of("1.5"),
        Shape::Literal(CoreSchemaScalarKind::FloatingPoint)
    );
    assert_eq!(
        shape_of("true"),
        Shape::Literal(CoreSchemaScalarKind::Boolean)
    );
    assert_eq!(shape_of(""), Shape::Literal(CoreSchemaScalarKind::Null));
    assert_eq!(
        shape_of("'3'"),
        Shape::Literal(CoreSchemaScalarKind::String)
    );
    assert_eq!(
        shape_of(indoc! {r#"
            |
              3"#}),
        Shape::Literal(CoreSchemaScalarKind::String)
    );
}

#[test]
fn a_literal_keeps_its_decoded_value_and_style() {
    let fixture = Fixture::new("field: 'a''b'\n");
    let tree = fixture.tree();
    let TemplateScalar::Literal(literal) = scalar(value(&tree.root, "field")) else {
        panic!();
    };
    assert_eq!(literal.value, "a'b");
    assert_eq!(literal.style, ScalarStyle::SingleQuoted);
}

#[test]
fn an_expression_with_syntax_errors_stays_an_expression() {
    let fixture = Fixture::new("env: \"${{ fromJSON( }}\"\n");
    let tree = fixture.tree();
    let env = value(&tree.root, "env");
    let expression = env.single_expression().unwrap();
    assert!(!expression.syntax_errors.is_empty());
    assert!(matches!(
        expression.expression.kind,
        ExpressionKind::FunctionCall { .. }
    ));
    assert!(tree.problems.is_empty());
}

#[test]
fn an_unterminated_expression_is_a_problem_and_the_value_stays_literal() {
    let fixture = Fixture::new("run: echo ${{ a }} ${{ github.ref\n");
    let tree = fixture.tree();
    assert_eq!(
        scalar(value(&tree.root, "run")),
        &TemplateScalar::Literal(actionlint_template_tree::LiteralScalar {
            value: "echo ${{ a }} ${{ github.ref",
            style: ScalarStyle::Plain,
            core_schema_kind: CoreSchemaScalarKind::String,
        })
    );
    assert_eq!(tree.problems.len(), 1);
    let problem = &tree.problems[0];
    assert_eq!(fixture.slice(problem.span), "${{ github.ref");
    let TemplateProblemKind::UnterminatedExpression {
        opening_delimiter_span,
    } = problem.kind
    else {
        panic!("{problem:?}");
    };
    assert_eq!(fixture.slice(opening_delimiter_span), "${{");
}
