use actionlint_template_tree::{TemplateProblemKind, TemplateScalar};
use actionlint_yaml_syntax::{CoreSchemaScalarKind, ScalarStyle};
use indoc::indoc;

use crate::common::{Fixture, scalar, value};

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
    assert_eq!(
        read("!!str 123"),
        (Some(CoreSchemaScalarKind::String), vec![])
    );
    assert_eq!(
        read(indoc! {r#"
            !!str |
              a"#}),
        (Some(CoreSchemaScalarKind::String), vec![])
    );
    assert_eq!(read("!!str ${{ x }}"), (None, vec![]));
    assert_eq!(
        read("!<tag:yaml.org,2002:str> true"),
        (Some(CoreSchemaScalarKind::String), vec![])
    );
}

#[test]
fn core_schema_tags_on_plain_scalars_set_the_kind() {
    assert_eq!(
        read("!!int 5"),
        (Some(CoreSchemaScalarKind::Integer), vec![])
    );
    assert_eq!(
        read("!!float 1"),
        (Some(CoreSchemaScalarKind::FloatingPoint), vec![])
    );
    assert_eq!(
        read("!!float .5e3"),
        (Some(CoreSchemaScalarKind::FloatingPoint), vec![])
    );
    assert_eq!(
        read("!!bool TRUE"),
        (Some(CoreSchemaScalarKind::Boolean), vec![])
    );
    assert_eq!(read("!!null ~"), (Some(CoreSchemaScalarKind::Null), vec![]));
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
        assert_eq!(
            read(field),
            (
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
    assert_eq!(
        read("!!int \"5\""),
        (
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
    assert_eq!(
        read("!custom x"),
        (
            Some(CoreSchemaScalarKind::String),
            vec![(
                "!custom".to_owned(),
                TemplateProblemKind::UnsupportedScalarTag {
                    resolved_tag: Some("!custom".to_owned())
                }
            )]
        )
    );
    assert_eq!(
        read("! x"),
        (Some(CoreSchemaScalarKind::String), Vec::new())
    );
    assert_eq!(
        read("! 12"),
        (Some(CoreSchemaScalarKind::String), Vec::new())
    );
}

#[test]
fn tags_on_collections_are_kept_without_problems() {
    let fixture = Fixture::new("field: !!map {a: b}\n");
    let tree = fixture.tree();
    let field = value(&tree.root, "field");
    assert_eq!(fixture.slice(field.tag().unwrap().span), "!!map");
    assert!(field.anchor().is_none());
    assert!(tree.problems.is_empty());
}
