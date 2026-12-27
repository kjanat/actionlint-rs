use crate::template_tree::TemplateProblemKind;
use crate::template_tree::TemplateScalar;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::ScalarStyle;
use indoc::indoc;

use crate::template_tree::tests::common::Fixture;
use crate::template_tree::tests::common::scalar;
use crate::template_tree::tests::common::value;

fn read(
    field: &str,
) -> (
    Option<CoreSchemaScalarKind>,
    Vec<(String, TemplateProblemKind)>,
) {
    let fixture = Fixture::new(&format!("field: {field}\n"));
    let tree = fixture.tree();
    let kind = match scalar(value(&tree.root, "field")) {
        TemplateScalar::Literal(literal) => Some(literal.core_schema_kind),
        TemplateScalar::SingleExpression(_)
        | TemplateScalar::ExpressionStringLiteral(_)
        | TemplateScalar::InsertDirective(_)
        | TemplateScalar::Interpolated(_) => None,
    };
    let problems = tree
        .problems
        .iter()
        .map(|problem| (fixture.slice(problem.span).to_owned(), problem.kind.clone()))
        .collect();
    (kind, problems)
}

#[test]
fn a_string_tag_reads_any_style_as_a_string_with_expressions() {
    similar_asserts::assert_eq!(
        actual: read("!!str 123"),
        expected: (Some(CoreSchemaScalarKind::String), vec![])
    );
    similar_asserts::assert_eq!(
        actual: read(indoc! {r#"
            !!str |
              a"#}),
        expected: (Some(CoreSchemaScalarKind::String), vec![])
    );
    similar_asserts::assert_eq!(actual: read("!!str ${{ x }}"), expected: (None, vec![]));
    similar_asserts::assert_eq!(
        actual: read("!<tag:yaml.org,2002:str> true"),
        expected: (Some(CoreSchemaScalarKind::String), vec![])
    );
}

#[test]
fn core_schema_tags_on_plain_scalars_set_the_kind() {
    similar_asserts::assert_eq!(
        actual: read("!!int 5"),
        expected: (Some(CoreSchemaScalarKind::Integer), vec![])
    );
    similar_asserts::assert_eq!(
        actual: read("!!float 1"),
        expected: (Some(CoreSchemaScalarKind::FloatingPoint), vec![])
    );
    similar_asserts::assert_eq!(
        actual: read("!!float .5e3"),
        expected: (Some(CoreSchemaScalarKind::FloatingPoint), vec![])
    );
    similar_asserts::assert_eq!(
        actual: read("!!bool TRUE"),
        expected: (Some(CoreSchemaScalarKind::Boolean), vec![])
    );
    similar_asserts::assert_eq!(actual: read("!!null ~"), expected: (Some(CoreSchemaScalarKind::Null), vec![]));
}

#[test]
fn a_value_the_tag_rejects_is_a_problem() {
    for (field, tag_kind) in [
        ("!!int abc", CoreSchemaScalarKind::Integer),
        ("!!int ${{ x }}", CoreSchemaScalarKind::Integer),
        ("!!float 0x1A", CoreSchemaScalarKind::FloatingPoint),
        ("!!float 0o7", CoreSchemaScalarKind::FloatingPoint),
        ("!!bool yes", CoreSchemaScalarKind::Boolean),
    ] {
        similar_asserts::assert_eq!(
            actual: read(field),
            expected: (
                Some(CoreSchemaScalarKind::String),
                vec![(
                    field.to_owned(),
                    TemplateProblemKind::ScalarValueDoesNotMatchTag { tag_kind }
                )]
            ),
            "{field}"
        );
    }
}

#[test]
fn a_tag_other_than_string_on_a_quoted_or_block_scalar_is_a_problem() {
    similar_asserts::assert_eq!(
        actual: read("!!int \"5\""),
        expected: (
            Some(CoreSchemaScalarKind::String),
            vec![(
                "!!int".to_owned(),
                TemplateProblemKind::TagNotAllowedOnScalarStyle {
                    style: ScalarStyle::DoubleQuoted
                }
            )]
        )
    );
}

#[test]
fn an_unknown_tag_on_a_plain_scalar_is_a_problem() {
    similar_asserts::assert_eq!(
        actual: read("!custom x"),
        expected: (
            Some(CoreSchemaScalarKind::String),
            vec![(
                "!custom".to_owned(),
                TemplateProblemKind::UnsupportedScalarTag {
                    resolved_tag: Some("!custom".to_owned())
                }
            )]
        )
    );
    similar_asserts::assert_eq!(
        actual: read("! x"),
        expected: (Some(CoreSchemaScalarKind::String), Vec::new())
    );
    similar_asserts::assert_eq!(
        actual: read("! 12"),
        expected: (Some(CoreSchemaScalarKind::String), Vec::new())
    );
}

#[test]
fn tags_on_collections_are_kept_without_problems() {
    let fixture = Fixture::new("field: !!map {a: b}\n");
    let tree = fixture.tree();
    let field = value(&tree.root, "field");
    similar_asserts::assert_eq!(
        actual: fixture.slice(field.tag().unwrap().span),
        expected: "!!map"
    );
    similar_asserts::assert_eq!(actual: field.anchor(), expected: None);
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_tag_handle_from_a_directive_resolves_to_its_core_schema_kind() {
    let fixture = Fixture::new(indoc! {r#"
        %TAG !y! tag:yaml.org,2002:
        ---
        field: !y!int 5
    "#});
    let tree = fixture.tree();
    let TemplateScalar::Literal(literal) = scalar(value(&tree.root, "field")) else {
        panic!("{:?}", value(&tree.root, "field"));
    };
    similar_asserts::assert_eq!(
        actual: literal.core_schema_kind,
        expected: CoreSchemaScalarKind::Integer
    );
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}
