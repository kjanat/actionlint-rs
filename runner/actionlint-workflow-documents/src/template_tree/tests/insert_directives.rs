use crate::template_tree::MappingKey;
use crate::template_tree::TemplateNodeKind;
use crate::template_tree::TemplateProblemKind;
use crate::template_tree::TemplateScalar;
use indoc::indoc;

use crate::template_tree::tests::common::Fixture;
use crate::template_tree::tests::common::value;

#[test]
fn env_mapping_keeps_two_insert_directives_in_source_order() {
    let fixture = Fixture::new(indoc! {r#"
            env:
              A: x
              ${{ insert }}: ${{ fromJSON(vars.ONE) }}
              ${{insert}}: {B: y}
        "#});
    let tree = fixture.tree();
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
    let env = value(&tree.root, "env").as_mapping().unwrap();
    let directives: Vec<_> = env.insert_directive_entries().collect();
    similar_asserts::assert_eq!(actual: directives.len(), expected: 2);
    let MappingKey::InsertDirective(first) = directives[0].key_kind() else {
        panic!();
    };
    similar_asserts::assert_eq!(
        actual: fixture.slice(first.delimited_span),
        expected: "${{ insert }}"
    );
    similar_asserts::assert_eq!(actual: fixture.slice(first.inner_span), expected: " insert ");
    similar_asserts::assert_eq!(
        actual: directives[0]
            .value
            .single_expression()
            .map(|expression| fixture.slice(expression.delimited_span)),
        expected: Some("${{ fromJSON(vars.ONE) }}")
    );
    similar_asserts::assert_eq!(
        actual: fixture.slice(directives[1].key.span),
        expected: "${{insert}}"
    );
    let inserted_keys: Vec<_> = directives[1]
        .value
        .as_mapping()
        .unwrap()
        .entries_with_text_keys()
        .map(|(key, _)| key)
        .collect();
    similar_asserts::assert_eq!(
        actual: (fixture.slice(directives[1].value.span), inserted_keys),
        expected: ("{B: y}", vec!["B"])
    );
    similar_asserts::assert_eq!(actual: directives[1].key_kind().text(), expected: None);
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
        similar_asserts::assert_eq!(actual: key_shape(key), expected: (Some("insert directive"), vec![]), "{key}");
    }
    for key in [
        "${{ INSERT }}",
        "${{ Insert }}",
        "${{ insertx }}",
        "${{ insert.x }}",
    ] {
        similar_asserts::assert_eq!(actual: key_shape(key), expected: (Some("expression"), vec![]), "{key}");
    }
}

#[test]
fn insert_with_parameters_is_a_problem_and_the_key_stays_literal() {
    similar_asserts::assert_eq!(
        actual: key_shape("${{ insert foo }}"),
        expected: (
            Some("literal"),
            vec![TemplateProblemKind::InsertDirectiveWithParameters { parameter_count: 1 }]
        )
    );
    similar_asserts::assert_eq!(
        actual: key_shape("${{ insert format('a b', (c d)) }}"),
        expected: (
            Some("literal"),
            vec![TemplateProblemKind::InsertDirectiveWithParameters { parameter_count: 1 }]
        )
    );
    similar_asserts::assert_eq!(
        actual: key_shape("${{ insert 'a b'  c }}"),
        expected: (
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
        similar_asserts::assert_eq!(
            actual: key_shape(key),
            expected: (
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
    similar_asserts::assert_eq!(
        actual: kinds,
        expected: [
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
    let TemplateNodeKind::Scalar(TemplateScalar::InsertDirective(directive)) =
        &value(&tree.root, "value").kind
    else {
        panic!("{:?}", value(&tree.root, "value").kind);
    };
    similar_asserts::assert_eq!(
        actual: fixture.slice(directive.delimited_span),
        expected: "${{ insert }}"
    );
    similar_asserts::assert_eq!(
        actual: value(&tree.root, "value").expressions().count(),
        expected: 0
    );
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
    let inserted_keys: Vec<_> = inner
        .value
        .as_mapping()
        .unwrap()
        .entries_with_text_keys()
        .map(|(key, _)| key)
        .collect();
    similar_asserts::assert_eq!(
        actual: (fixture.slice(inner.value.span), inserted_keys),
        expected: ("{extra: [1, 2]}", vec!["extra"])
    );
}
