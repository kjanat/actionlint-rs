use actionlint_template_tree::{TemplateNodeKind, TemplateProblemKind, UnavailableReason};
use indoc::indoc;

use crate::common::{Fixture, only_expression, value};

#[test]
fn an_alias_reads_its_anchor_node_and_keeps_both_spans() {
    let fixture = Fixture::new(indoc! {r#"
        base: &b {x: '${{ a.b }}'}
        use: *b
    "#});
    let tree = fixture.tree();
    assert!(tree.problems.is_empty(), "{:?}", tree.problems);
    let base = value(&tree.root, "base");
    assert_eq!(base.reached_through_alias, None);
    assert_eq!(base.anchor().unwrap().name, "b");
    let used = value(&tree.root, "use");
    let alias_use = used.reached_through_alias.unwrap();
    assert_eq!(fixture.slice(alias_use.alias.span), "*b");
    assert_eq!(fixture.slice(alias_use.anchor.anchor_span), "&b");
    assert_eq!(fixture.slice(used.span), "&b {x: '${{ a.b }}'}");
    assert_eq!(fixture.slice(used.usage_span()), "*b");
    assert_eq!(fixture.slice(base.usage_span()), "&b {x: '${{ a.b }}'}");
    let inner = value(used, "x");
    assert_eq!(inner.reached_through_alias, Some(alias_use));
    assert_eq!(fixture.slice(inner.usage_span()), "*b");
    assert_eq!(
        fixture.slice(only_expression(inner).delimited_span),
        "${{ a.b }}"
    );
    assert_eq!(tree.root.expressions().count(), 2);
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
    assert_eq!(
        fixture.slice(c.reached_through_alias.unwrap().alias.span),
        "*b"
    );
    let item_use = item.reached_through_alias.unwrap();
    assert_eq!(fixture.slice(item_use.alias.span), "*a");
    assert_eq!(fixture.slice(item.span), "&a x");
    assert!(tree.problems.is_empty());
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
        assert_eq!(
            entry.value.kind,
            TemplateNodeKind::Unavailable(UnavailableReason::RecursiveAlias)
        );
        assert_eq!(fixture.slice(entry.value.span), "*values");
    }
    let problems: Vec<_> = tree
        .problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), problem.kind.clone()))
        .collect();
    let anchor_span = fixture.document().anchor_definitions[0].anchor_span;
    assert_eq!(
        problems,
        [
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
    assert_eq!(fixture.slice(anchor_span), "&values");
}

#[test]
fn an_alias_carrying_its_own_anchor_is_recursive() {
    let fixture = Fixture::new("a: &x *x\n");
    let tree = fixture.tree();
    assert_eq!(
        value(&tree.root, "a").kind,
        TemplateNodeKind::Unavailable(UnavailableReason::RecursiveAlias)
    );
    assert_eq!(tree.problems.len(), 1);
}

#[test]
fn an_undefined_alias_is_unavailable_and_left_to_the_yaml_parser() {
    let fixture = Fixture::new("a: *missing\n");
    let tree = fixture.tree();
    let a = value(&tree.root, "a");
    assert_eq!(
        a.kind,
        TemplateNodeKind::Unavailable(UnavailableReason::UndefinedAlias)
    );
    assert_eq!(fixture.slice(a.span), "*missing");
    assert!(tree.problems.is_empty());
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
    assert_eq!(spans, ["${{ x }}", "${{ x }}", "${{ x }}"]);
    let items = &value(&tree.root, "b").as_sequence().unwrap().items;
    assert!(items.iter().all(|item| item.is_single_expression()));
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
    assert_eq!(fixture.slice(used.problem_span()), "*b");
    assert_eq!(fixture.slice(value(used, "x").problem_span()), "y");
    let base = value(&tree.root, "base");
    assert_eq!(fixture.slice(base.problem_span()), "&b {x: y}");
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
    assert_eq!(
        spans,
        [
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
