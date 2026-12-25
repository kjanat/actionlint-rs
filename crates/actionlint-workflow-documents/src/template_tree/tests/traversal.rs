use crate::template_tree::tests::common::Fixture;
use indoc::indoc;

#[test]
fn subtree_expressions_are_walked_in_source_order_with_keys_before_values() {
    let fixture = Fixture::new(indoc! {r#"
            ${{ k1 }}: ${{ v1 }}
            list:
              - a ${{ i1 }} ${{ i2 }}
              - ${{ 'lit' }}
              - ['${{ i3 }}']
            last: ${{ v2 }}
        "#});
    let tree = fixture.tree();
    let walked: Vec<_> = tree
        .root
        .expressions()
        .map(|expression| fixture.slice(expression.delimited_span))
        .collect();
    similar_asserts::assert_eq!(
        actual: walked,
        expected: [
            "${{ k1 }}",
            "${{ v1 }}",
            "${{ i1 }}",
            "${{ i2 }}",
            "${{ 'lit' }}",
            "${{ i3 }}",
            "${{ v2 }}",
        ]
    );
}

#[test]
fn unavailable_nodes_have_no_expressions() {
    let fixture = Fixture::new("a: *missing\n");
    let tree = fixture.tree();
    similar_asserts::assert_eq!(actual: tree.root.expressions().count(), expected: 0);
}
