use crate::template_tree::ExpressionMappingKey;
use crate::template_tree::KeyComparison;
use crate::template_tree::MappingKey;
use crate::template_tree::TemplateProblemKind;
use indoc::indoc;

use crate::template_tree::tests::common::Fixture;
use crate::template_tree::tests::common::value;

#[test]
fn expression_keys_are_kept_as_expressions() {
    let fixture = Fixture::new(indoc! {r#"
        ${{ matrix.key }}: a
        prefix-${{ x }}: b
    "#});
    let tree = fixture.tree();
    let mapping = tree.root.as_mapping().unwrap();
    let MappingKey::Expression(ExpressionMappingKey::SingleExpression(single)) =
        mapping.entries[0].key_kind()
    else {
        panic!();
    };
    similar_asserts::assert_eq!(
        actual: fixture.slice(single.delimited_span),
        expected: "${{ matrix.key }}"
    );
    let MappingKey::Expression(ExpressionMappingKey::Interpolated(interpolated)) =
        mapping.entries[1].key_kind()
    else {
        panic!("{:?}", mapping.entries[1].key_kind());
    };
    let interpolated_expressions: Vec<_> = interpolated
        .expressions()
        .map(|expression| fixture.slice(expression.delimited_span))
        .collect();
    similar_asserts::assert_eq!(actual: interpolated_expressions, expected: ["${{ x }}"]);
    similar_asserts::assert_eq!(actual: mapping.entries[1].key_kind().text(), expected: None);
    similar_asserts::assert_eq!(actual: mapping.entries_with_text_keys().count(), expected: 0);
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_string_literal_expression_key_is_found_by_its_string() {
    let fixture = Fixture::new("\"${{ 'include' }}\": [{base: two}]\n");
    let tree = fixture.tree();
    let mapping = tree.root.as_mapping().unwrap();
    let MappingKey::ExpressionStringLiteral(literal) = mapping.entries[0].key_kind() else {
        panic!();
    };
    similar_asserts::assert_eq!(
        actual: fixture.slice(literal.expression.delimited_span),
        expected: "${{ 'include' }}"
    );
    let entry = mapping
        .first_entry_with_key("include", KeyComparison::Exact)
        .unwrap();
    similar_asserts::assert_eq!(actual: fixture.slice(entry.value.span), expected: "[{base: two}]");
}

#[test]
fn duplicate_keys_are_kept_and_looked_up_with_the_chosen_comparison() {
    let fixture = Fixture::new(indoc! {r#"
        Name: 1
        name: 2
        name: 3
        other: 4
    "#});
    let tree = fixture.tree();
    let mapping = tree.root.as_mapping().unwrap();
    let texts: Vec<_> = mapping
        .entries_with_text_keys()
        .map(|(text, entry)| (text, fixture.slice(entry.value.span)))
        .collect();
    similar_asserts::assert_eq!(
        actual: texts,
        expected: [("Name", "1"), ("name", "2"), ("name", "3"), ("other", "4")]
    );
    let exact: Vec<_> = mapping
        .entries_with_key("name", KeyComparison::Exact)
        .map(|entry| fixture.slice(entry.value.span))
        .collect();
    similar_asserts::assert_eq!(actual: exact, expected: ["2", "3"]);
    let folded: Vec<_> = mapping
        .entries_with_key("NAME", KeyComparison::AsciiCaseInsensitive)
        .map(|entry| fixture.slice(entry.value.span))
        .collect();
    similar_asserts::assert_eq!(actual: folded, expected: ["1", "2", "3"]);
    similar_asserts::assert_eq!(
        actual: mapping.first_entry_with_key("NAME", KeyComparison::Exact),
        expected: None
    );
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_non_scalar_key_is_kept_and_reported() {
    let fixture = Fixture::new(indoc! {r#"
        ? [a, b]
        : sequence
        ? {c: d}
        : mapping
    "#});
    let tree = fixture.tree();
    let mapping = tree.root.as_mapping().unwrap();
    for entry in &mapping.entries {
        let MappingKey::NonScalar(node) = entry.key_kind() else {
            panic!();
        };
        similar_asserts::assert_eq!(actual: node, expected: &entry.key);
        similar_asserts::assert_eq!(actual: entry.key_kind().text(), expected: None);
    }
    let problems: Vec<_> = tree
        .problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), problem.kind.clone()))
        .collect();
    similar_asserts::assert_eq!(
        actual: problems,
        expected: [
            ("[a, b]", TemplateProblemKind::NonScalarMappingKey),
            ("{c: d}", TemplateProblemKind::NonScalarMappingKey),
        ]
    );
}

#[test]
fn node_accessors_return_nothing_for_other_kinds() {
    let fixture = Fixture::new(indoc! {r#"
        list: [a]
        map: {b: c}
    "#});
    let tree = fixture.tree();
    let list = value(&tree.root, "list");
    let map = value(&tree.root, "map");
    similar_asserts::assert_eq!(actual: list.as_mapping(), expected: None);
    similar_asserts::assert_eq!(actual: list.as_scalar(), expected: None);
    similar_asserts::assert_eq!(actual: map.as_sequence(), expected: None);
    similar_asserts::assert_eq!(actual: map.single_expression(), expected: None);
    similar_asserts::assert_eq!(actual: value(map, "b").single_expression(), expected: None);
    similar_asserts::assert_eq!(
        actual: (map.is_single_expression(), value(map, "b").is_single_expression()),
        expected: (false, false)
    );
}
