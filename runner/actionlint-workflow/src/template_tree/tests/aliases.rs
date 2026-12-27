use crate::template_tree::TemplateNodeKind;
use crate::template_tree::TemplateProblemKind;
use crate::template_tree::read_template_tree;
use crate::template_tree::template_nodes::UnavailableReason;
use indoc::indoc;

use crate::template_tree::tests::common::Fixture;
use crate::template_tree::tests::common::NESTING_DEPTH_LIMIT;
use crate::template_tree::tests::common::only_expression;
use crate::template_tree::tests::common::value;

#[test]
fn an_alias_reads_its_anchor_node_and_keeps_both_spans() {
    let fixture = Fixture::new(indoc! {r#"
        base: &b {x: '${{ a.b }}'}
        use: *b
    "#});
    let tree = fixture.tree();
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
    let base = value(&tree.root, "base");
    similar_asserts::assert_eq!(actual: base.reached_through_alias, expected: None);
    similar_asserts::assert_eq!(actual: base.anchor().unwrap().name, expected: "b");
    let used = value(&tree.root, "use");
    let alias_use = used.reached_through_alias.unwrap();
    similar_asserts::assert_eq!(actual: fixture.slice(alias_use.alias.span), expected: "*b");
    similar_asserts::assert_eq!(
        actual: fixture.slice(alias_use.anchor.anchor_span),
        expected: "&b"
    );
    similar_asserts::assert_eq!(actual: fixture.slice(used.span), expected: "&b {x: '${{ a.b }}'}");
    similar_asserts::assert_eq!(actual: fixture.slice(used.usage_span()), expected: "*b");
    similar_asserts::assert_eq!(
        actual: fixture.slice(base.usage_span()),
        expected: "&b {x: '${{ a.b }}'}"
    );
    let inner = value(used, "x");
    similar_asserts::assert_eq!(actual: inner.reached_through_alias, expected: Some(alias_use));
    similar_asserts::assert_eq!(actual: fixture.slice(inner.usage_span()), expected: "*b");
    similar_asserts::assert_eq!(
        actual: fixture.slice(only_expression(inner).delimited_span),
        expected: "${{ a.b }}"
    );
    similar_asserts::assert_eq!(actual: tree.root.expressions().count(), expected: 2);
}

#[test]
fn a_nested_alias_marks_its_own_use() {
    let fixture = Fixture::new(indoc! {r#"
        a: &a x
        b: &b [*a]
        c: *b
    "#});
    let tree = fixture.tree();
    let c = value(&tree.root, "c");
    let item = &c.as_sequence().unwrap().items[0];
    similar_asserts::assert_eq!(
        actual: fixture.slice(c.reached_through_alias.unwrap().alias.span),
        expected: "*b"
    );
    let item_use = item.reached_through_alias.unwrap();
    similar_asserts::assert_eq!(actual: fixture.slice(item_use.alias.span), expected: "*a");
    similar_asserts::assert_eq!(actual: fixture.slice(item.span), expected: "&a x");
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_recursive_alias_is_reported_and_unavailable() {
    let fixture = Fixture::new(indoc! {r#"
            with: &values
              '${{ insert }}': *values
              '${{insert}}': *values
        "#});
    let tree = fixture.tree();
    let entries = &value(&tree.root, "with").as_mapping().unwrap().entries;
    for entry in entries {
        similar_asserts::assert_eq!(
            actual: entry.value.kind,
            expected: TemplateNodeKind::Unavailable(UnavailableReason::RecursiveAlias)
        );
        similar_asserts::assert_eq!(actual: fixture.slice(entry.value.span), expected: "*values");
    }
    let problems: Vec<_> = tree
        .problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), problem.kind.clone()))
        .collect();
    let anchor_span = fixture.document().anchor_definitions[0].anchor_span;
    similar_asserts::assert_eq!(
        actual: problems,
        expected: [
            (
                "*values",
                TemplateProblemKind::RecursiveAlias { anchor_span }
            ),
            (
                "*values",
                TemplateProblemKind::RecursiveAlias { anchor_span }
            ),
        ]
    );
    similar_asserts::assert_eq!(actual: fixture.slice(anchor_span), expected: "&values");
}

#[test]
fn an_alias_carrying_its_own_anchor_is_recursive() {
    let fixture = Fixture::new("a: &x *x\n");
    let tree = fixture.tree();
    similar_asserts::assert_eq!(
        actual: value(&tree.root, "a").kind,
        expected: TemplateNodeKind::Unavailable(UnavailableReason::RecursiveAlias)
    );
    similar_asserts::assert_eq!(actual: tree.problems.len(), expected: 1);
}

#[test]
fn an_undefined_alias_is_unavailable_and_left_to_the_yaml_parser() {
    let fixture = Fixture::new("a: *missing\n");
    let tree = fixture.tree();
    let a = value(&tree.root, "a");
    similar_asserts::assert_eq!(
        actual: a.kind,
        expected: TemplateNodeKind::Unavailable(UnavailableReason::UndefinedAlias)
    );
    similar_asserts::assert_eq!(actual: fixture.slice(a.span), expected: "*missing");
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_repeated_alias_is_read_each_time() {
    let fixture = Fixture::new(indoc! {r#"
        a: &a ${{ x }}
        b: [*a, *a]
    "#});
    let tree = fixture.tree();
    let spans: Vec<_> = tree
        .root
        .expressions()
        .map(|expression| fixture.slice(expression.delimited_span))
        .collect();
    similar_asserts::assert_eq!(actual: spans, expected: ["${{ x }}", "${{ x }}", "${{ x }}"]);
    let items = &value(&tree.root, "b").as_sequence().unwrap().items;
    let uses: Vec<_> = items
        .iter()
        .map(|item| {
            (
                item.is_single_expression(),
                fixture.slice(item.usage_span()),
            )
        })
        .collect();
    similar_asserts::assert_eq!(actual: uses, expected: [(true, "*a"), (true, "*a")]);
    assert_ne!(items[0].usage_span(), items[1].usage_span());
}

#[test]
fn a_problem_in_a_node_below_an_alias_is_placed_at_the_anchored_node() {
    let fixture = Fixture::new(indoc! {r#"
        base: &b {x: y}
        use: *b
    "#});
    let tree = fixture.tree();
    let used = value(&tree.root, "use");
    similar_asserts::assert_eq!(actual: fixture.slice(used.problem_span()), expected: "*b");
    similar_asserts::assert_eq!(actual: fixture.slice(value(used, "x").problem_span()), expected: "y");
    let base = value(&tree.root, "base");
    similar_asserts::assert_eq!(actual: fixture.slice(base.problem_span()), expected: "&b {x: y}");
}

#[test]
fn a_template_problem_below_an_alias_is_reported_at_the_anchored_node() {
    let fixture = Fixture::new(indoc! {r#"
        base: &b
          - [k]: v
          - ${{ insert }}
        use: *b
    "#});
    let tree = fixture.tree();
    let spans: Vec<(&str, &TemplateProblemKind)> = tree
        .problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), &problem.kind))
        .collect();
    similar_asserts::assert_eq!(
        actual: spans,
        expected: [
            ("[k]", &TemplateProblemKind::NonScalarMappingKey),
            (
                "${{ insert }}",
                &TemplateProblemKind::InsertDirectiveOutsideMappingKey
            ),
            ("[k]", &TemplateProblemKind::NonScalarMappingKey),
            (
                "${{ insert }}",
                &TemplateProblemKind::InsertDirectiveOutsideMappingKey
            ),
        ]
    );
}

#[test]
fn an_alias_reads_the_most_recent_anchor_of_a_repeated_name() {
    let fixture = Fixture::new(indoc! {r#"
        a: &x one
        b: *x
        c: &x two
        d: *x
    "#});
    let tree = fixture.tree();
    let read_nodes: Vec<_> = ["b", "d"]
        .into_iter()
        .map(|key| fixture.slice(value(&tree.root, key).span))
        .collect();
    similar_asserts::assert_eq!(actual: read_nodes, expected: ["&x one", "&x two"]);
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn an_alias_to_an_anchor_of_an_earlier_document_is_unavailable() {
    let fixture = Fixture::new(indoc! {r#"
        a: &x 1
        ---
        b: *x
    "#});
    let tree = read_template_tree(&fixture.stream.documents[1], NESTING_DEPTH_LIMIT);
    similar_asserts::assert_eq!(
        actual: value(&tree.root, "b").kind,
        expected: TemplateNodeKind::Unavailable(UnavailableReason::UndefinedAlias)
    );
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}
