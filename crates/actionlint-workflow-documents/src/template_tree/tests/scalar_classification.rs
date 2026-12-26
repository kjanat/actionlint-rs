use crate::template_tree::InterpolationSegment;
use crate::template_tree::LiteralScalar;
use crate::template_tree::TemplateProblemKind;
use crate::template_tree::TemplateScalar;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::SyntaxErrorKind;
use actionlint_github_actions_expressions::syntax::TokenKind;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::ScalarStyle;
use indoc::indoc;

use crate::template_tree::tests::common::Fixture;
use crate::template_tree::tests::common::scalar;
use crate::template_tree::tests::common::value;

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
    similar_asserts::assert_eq!(
        actual: shape_of("  ${{ '' }}   "),
        expected: Shape::ExpressionStringLiteral(String::new())
    );
    similar_asserts::assert_eq!(
        actual: shape_of("\"  ${{ '' }}  \""),
        expected: interpolated(&["  ", "< '' >", "  "])
    );
    similar_asserts::assert_eq!(
        actual: shape_of(indoc! {r#"
            |
                  ${{ '' }}"#}),
        expected: interpolated(&["< '' >", "\n"])
    );
    similar_asserts::assert_eq!(
        actual: shape_of(indoc! {r#"
            |-
                  ${{ fromJSON('{}') }}"#}),
        expected: Shape::SingleExpression
    );
    similar_asserts::assert_eq!(
        actual: shape_of("  ${{ fromJSON('{}') }}   "),
        expected: Shape::SingleExpression
    );
    similar_asserts::assert_eq!(
        actual: shape_of("\" ${{ fromJSON('{}') }} \""),
        expected: interpolated(&[" ", "< fromJSON('{}') >", " "])
    );
    similar_asserts::assert_eq!(
        actual: shape_of(indoc! {r#"
            |
                  ${{ fromJSON('{}') }}"#}),
        expected: interpolated(&["< fromJSON('{}') >", "\n"])
    );
}

#[test]
fn a_whole_value_string_literal_expression_reads_as_its_string() {
    similar_asserts::assert_eq!(
        actual: shape_of("${{ './action' }}"),
        expected: Shape::ExpressionStringLiteral("./action".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: shape_of("\"  ${{ './action' }}  \""),
        expected: interpolated(&["  ", "< './action' >", "  "])
    );
    similar_asserts::assert_eq!(
        actual: shape_of(indoc! {r#"
            |-
                      ${{ './action' }}"#}),
        expected: Shape::ExpressionStringLiteral("./action".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: shape_of("${{ 'it''s' }}"),
        expected: Shape::ExpressionStringLiteral("it's".to_owned())
    );
    similar_asserts::assert_eq!(actual: shape_of("${{ ('grouped') }}"), expected: Shape::SingleExpression);
    similar_asserts::assert_eq!(actual: shape_of("${{ 'a' b }}"), expected: Shape::SingleExpression);
    similar_asserts::assert_eq!(
        actual: shape_of("${{ 'unfinished }}"),
        expected: Shape::Literal(CoreSchemaScalarKind::String)
    );
}

#[test]
fn a_string_literal_expression_longer_than_the_runner_limit_stays_an_expression() {
    let at_limit = format!("${{{{ '{}' }}}}", "x".repeat(20998));
    similar_asserts::assert_eq!(
        actual: shape_of(&at_limit),
        expected: Shape::ExpressionStringLiteral("x".repeat(20998))
    );
    let over_limit = format!("${{{{ '{}' }}}}", "x".repeat(20999));
    similar_asserts::assert_eq!(actual: shape_of(&over_limit), expected: Shape::SingleExpression);
}

#[test]
fn several_expressions_and_text_keep_their_order() {
    similar_asserts::assert_eq!(
        actual: shape_of("a ${{ x }}${{ y }} b"),
        expected: interpolated(&["a ", "< x >", "< y >", " b"])
    );
    similar_asserts::assert_eq!(
        actual: shape_of("${{ x }}-${{ y }}"),
        expected: interpolated(&["< x >", "-", "< y >"])
    );
}

#[test]
fn values_without_an_opening_delimiter_are_literals_with_core_schema_kinds() {
    similar_asserts::assert_eq!(
        actual: shape_of("hello }} {{"),
        expected: Shape::Literal(CoreSchemaScalarKind::String)
    );
    similar_asserts::assert_eq!(actual: shape_of("3"), expected: Shape::Literal(CoreSchemaScalarKind::Integer));
    similar_asserts::assert_eq!(
        actual: shape_of("1.5"),
        expected: Shape::Literal(CoreSchemaScalarKind::FloatingPoint)
    );
    similar_asserts::assert_eq!(
        actual: shape_of("true"),
        expected: Shape::Literal(CoreSchemaScalarKind::Boolean)
    );
    similar_asserts::assert_eq!(actual: shape_of(""), expected: Shape::Literal(CoreSchemaScalarKind::Null));
    similar_asserts::assert_eq!(
        actual: shape_of("'3'"),
        expected: Shape::Literal(CoreSchemaScalarKind::String)
    );
    similar_asserts::assert_eq!(
        actual: shape_of(indoc! {r#"
            |
              3"#}),
        expected: Shape::Literal(CoreSchemaScalarKind::String)
    );
}

#[test]
fn a_literal_keeps_its_decoded_value_and_style() {
    let fixture = Fixture::new("field: 'a''b'\n");
    let tree = fixture.tree();
    let TemplateScalar::Literal(literal) = scalar(value(&tree.root, "field")) else {
        panic!();
    };
    similar_asserts::assert_eq!(actual: literal.value, expected: "a'b");
    similar_asserts::assert_eq!(actual: literal.style, expected: ScalarStyle::SingleQuoted);
}

#[test]
fn an_expression_with_syntax_errors_stays_an_expression() {
    let fixture = Fixture::new("env: \"${{ fromJSON( }}\"\n");
    let tree = fixture.tree();
    let env = value(&tree.root, "env");
    let expression = env.single_expression().unwrap();
    let syntax_errors: Vec<_> = expression
        .syntax_errors
        .iter()
        .map(|error| error.kind.clone())
        .collect();
    similar_asserts::assert_eq!(
        actual: syntax_errors,
        expected: [SyntaxErrorKind::UnexpectedTokenInsteadOfOperand {
            found: TokenKind::EndOfExpression
        }]
    );
    let ExpressionKind::FunctionCall { function, .. } = &expression.expression.kind else {
        panic!("{:?}", expression.expression.kind);
    };
    similar_asserts::assert_eq!(actual: function.spelling, expected: "fromJSON");
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn an_unterminated_expression_is_a_problem_and_the_value_stays_literal() {
    let fixture = Fixture::new("run: echo ${{ a }} ${{ github.ref\n");
    let tree = fixture.tree();
    similar_asserts::assert_eq!(
        actual: scalar(value(&tree.root, "run")),
        expected: &TemplateScalar::Literal(LiteralScalar {
            value: "echo ${{ a }} ${{ github.ref",
            style: ScalarStyle::Plain,
            core_schema_kind: CoreSchemaScalarKind::String,
        })
    );
    similar_asserts::assert_eq!(actual: tree.problems.len(), expected: 1);
    let problem = &tree.problems[0];
    similar_asserts::assert_eq!(actual: fixture.slice(problem.span), expected: "${{ github.ref");
    let TemplateProblemKind::UnterminatedExpression {
        opening_delimiter_span,
    } = problem.kind
    else {
        panic!("{problem:?}");
    };
    similar_asserts::assert_eq!(actual: fixture.slice(opening_delimiter_span), expected: "${{");
}
