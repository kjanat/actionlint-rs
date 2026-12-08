use crate::common::Fixture;

#[test]
fn subtree_expressions_are_walked_in_source_order_with_keys_before_values() {
    let fixture = Fixture::new(
        "${{ k1 }}: ${{ v1 }}\nlist:\n  - a ${{ i1 }} ${{ i2 }}\n  - ${{ 'lit' }}\n  - ['${{ i3 }}']\nlast: ${{ v2 }}\n",
    );
    let tree = fixture.tree();
    let walked: Vec<_> = tree
        .root
        .expressions()
        .map(|expression| fixture.slice(expression.delimited_span))
        .collect();
    assert_eq!(
        walked,
        [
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
    assert_eq!(tree.root.expressions().count(), 0);
}
