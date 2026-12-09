use actionlint_template_tree::{MappingKey, TemplateNodeKind, TemplateProblemKind, TemplateScalar};
use indoc::indoc;

use crate::common::{Fixture, value};

#[test]
fn env_mapping_keeps_two_insert_directives_in_source_order() {
    let fixture = Fixture::new(indoc! {r#"
            env:
              A: x
              ${{ insert }}: ${{ fromJSON(vars.ONE) }}
              ${{insert}}: {B: y}
        "#});
    let tree = fixture.tree();
    assert!(tree.problems.is_empty(), "{:?}", tree.problems);
    let env = value(&tree.root, "env").as_mapping().unwrap();
    let directives: Vec<_> = env.insert_directive_entries().collect();
    assert_eq!(directives.len(), 2);
    let MappingKey::InsertDirective(first) = directives[0].key_kind() else {
        panic!();
    };
    assert_eq!(fixture.slice(first.delimited_span), "${{ insert }}");
    assert_eq!(fixture.slice(first.inner_span), " insert ");
    assert!(directives[0].value.is_single_expression());
    assert_eq!(
        fixture.slice(directives[0].value.span),
        "${{ fromJSON(vars.ONE) }}"
    );
    assert_eq!(fixture.slice(directives[1].key.span), "${{insert}}");
    assert!(directives[1].value.as_mapping().is_some());
    assert_eq!(directives[1].key_kind().text(), None);
}

fn key_shape(key: &str) -> (Option<&'static str>, Vec<TemplateProblemKind>) {
    let fixture = Fixture::new(&format!("{key}: value\n"));
    let tree = fixture.tree();
    let entry = &tree.root.as_mapping().unwrap().entries[0];
    let shape = match entry.key_kind() {
        MappingKey::Literal(_) => "literal",
        MappingKey::ExpressionStringLiteral(_) => "expression string literal",
        MappingKey::InsertDirective(_) => "insert directive",
        MappingKey::Expression(_) => "expression",
        MappingKey::NonScalar(_) => "non-scalar",
        MappingKey::Unavailable(..) => "unavailable",
    };
    (
        Some(shape),
        tree.problems
            .into_iter()
            .map(|problem| problem.kind)
            .collect(),
    )
}

#[test]
fn insert_is_matched_case_sensitively_with_any_inner_whitespace() {
    for key in [
        "${{ insert }}",
        "${{insert}}",
        "'${{   insert\t}}'",
        "\"${{\\tinsert }}\"",
        "!!str ${{ insert }}",
    ] {
        assert_eq!(key_shape(key), (Some("insert directive"), vec![]), "{key}");
    }
    for key in [
        "${{ INSERT }}",
        "${{ Insert }}",
        "${{ insertx }}",
        "${{ insert.x }}",
    ] {
        assert_eq!(key_shape(key), (Some("expression"), vec![]), "{key}");
    }
}

#[test]
fn insert_with_parameters_is_a_problem_and_the_key_stays_literal() {
    assert_eq!(
        key_shape("${{ insert foo }}"),
        (
            Some("literal"),
            vec![TemplateProblemKind::InsertDirectiveWithParameters { parameter_count: 1 }]
        )
    );
    assert_eq!(
        key_shape("${{ insert format('a b', (c d)) }}"),
        (
            Some("literal"),
            vec![TemplateProblemKind::InsertDirectiveWithParameters { parameter_count: 1 }]
        )
    );
    assert_eq!(
        key_shape("${{ insert 'a b'  c }}"),
        (
            Some("literal"),
            vec![TemplateProblemKind::InsertDirectiveWithParameters { parameter_count: 2 }]
        )
    );
}

#[test]
fn insert_with_surrounding_text_is_a_problem_and_the_key_stays_literal() {
    for key in [
        "\" ${{ insert }}\"",
        "${{ x }}${{ insert }}",
        "a ${{ insert }}",
    ] {
        assert_eq!(
            key_shape(key),
            (
                Some("literal"),
                vec![TemplateProblemKind::InsertDirectiveWithSurroundingText]
            ),
            "{key}"
        );
    }
}

#[test]
fn insert_outside_a_mapping_key_is_a_problem() {
    let fixture = Fixture::new(indoc! {r#"
        value: ${{ insert }}
        list:
          - ${{ insert }}
    "#});
    let tree = fixture.tree();
    let kinds: Vec<_> = tree
        .problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), problem.kind.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            (
                "${{ insert }}",
                TemplateProblemKind::InsertDirectiveOutsideMappingKey
            ),
            (
                "${{ insert }}",
                TemplateProblemKind::InsertDirectiveOutsideMappingKey
            ),
        ]
    );
    assert!(matches!(
        value(&tree.root, "value").kind,
        TemplateNodeKind::Scalar(TemplateScalar::InsertDirective(_))
    ));
    assert!(value(&tree.root, "value").expressions().next().is_none());
}

#[test]
fn nested_insert_directives_are_recognised_in_inserted_mappings() {
    let fixture = Fixture::new(
        "matrix: {base: [one], '${{ insert }}': {'${{ insert }}': {extra: [1, 2]}}}\n",
    );
    let tree = fixture.tree();
    let matrix = value(&tree.root, "matrix").as_mapping().unwrap();
    let outer = matrix.insert_directive_entries().next().unwrap();
    let inner = outer
        .value
        .as_mapping()
        .unwrap()
        .insert_directive_entries()
        .next()
        .unwrap();
    assert!(inner.value.as_mapping().is_some());
}
