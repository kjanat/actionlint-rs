use actionlint_template_tree::{
    ExpressionMappingKey, KeyComparison, MappingKey, TemplateProblemKind,
};
use indoc::indoc;

use crate::common::{Fixture, value};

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
    assert_eq!(fixture.slice(single.delimited_span), "${{ matrix.key }}");
    assert!(matches!(
        mapping.entries[1].key_kind(),
        MappingKey::Expression(ExpressionMappingKey::Interpolated(_))
    ));
    assert_eq!(mapping.entries[1].key_kind().text(), None);
    assert_eq!(mapping.entries_with_text_keys().count(), 0);
    assert!(tree.problems.is_empty());
}

#[test]
fn a_string_literal_expression_key_is_found_by_its_string() {
    let fixture = Fixture::new("\"${{ 'include' }}\": [{base: two}]\n");
    let tree = fixture.tree();
    let mapping = tree.root.as_mapping().unwrap();
    let MappingKey::ExpressionStringLiteral(literal) = mapping.entries[0].key_kind() else {
        panic!();
    };
    assert_eq!(
        fixture.slice(literal.expression.delimited_span),
        "${{ 'include' }}"
    );
    let entry = mapping
        .first_entry_with_key("include", KeyComparison::Exact)
        .unwrap();
    assert!(entry.value.as_sequence().is_some());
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
    assert_eq!(
        texts,
        [("Name", "1"), ("name", "2"), ("name", "3"), ("other", "4")]
    );
    let exact: Vec<_> = mapping
        .entries_with_key("name", KeyComparison::Exact)
        .map(|entry| fixture.slice(entry.value.span))
        .collect();
    assert_eq!(exact, ["2", "3"]);
    let folded: Vec<_> = mapping
        .entries_with_key("NAME", KeyComparison::AsciiCaseInsensitive)
        .map(|entry| fixture.slice(entry.value.span))
        .collect();
    assert_eq!(folded, ["1", "2", "3"]);
    assert!(
        mapping
            .first_entry_with_key("NAME", KeyComparison::Exact)
            .is_none()
    );
    assert!(tree.problems.is_empty());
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
        assert_eq!(node, &entry.key);
        assert_eq!(entry.key_kind().text(), None);
    }
    let problems: Vec<_> = tree
        .problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), problem.kind.clone()))
        .collect();
    assert_eq!(
        problems,
        [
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
    assert!(list.as_mapping().is_none());
    assert!(list.as_scalar().is_none());
    assert!(map.as_sequence().is_none());
    assert!(!map.is_single_expression());
    assert!(!value(map, "b").is_single_expression());
}
