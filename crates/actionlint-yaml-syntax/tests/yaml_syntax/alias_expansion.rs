use actionlint_yaml_syntax::MAXIMUM_NODES_ADDED_BY_ALIASES;
use actionlint_yaml_syntax::MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES;
use actionlint_yaml_syntax::measure_alias_expansion;
use indoc::indoc;

use crate::common::parse;
use crate::common::slice;

/// Gives the added nodes, the added source bytes, and the first alias past the budget with the
/// text after it.
fn expansion_of(text: &str) -> (usize, usize, Option<(String, String)>) {
    let (source, stream, _) = parse(text);
    let expansion = measure_alias_expansion(&stream.documents[0]);
    let first_alias_past_the_budget = expansion.first_alias_past_the_budget.map(|alias| {
        let after = &text[alias.end().to_usize()..];
        (slice(&source, alias).to_owned(), after.to_owned())
    });
    (
        expansion.added_nodes,
        expansion.added_source_bytes,
        first_alias_past_the_budget,
    )
}

#[test]
fn an_alias_adds_the_nodes_and_the_source_bytes_of_its_anchored_node_and_of_the_aliases_in_it() {
    let nested = indoc! {r#"
        inner: &inner [x, x]
        outer: &outer [*inner, *inner]
        use: [*outer, *outer]
    "#};
    let (nodes_of_inner, bytes_of_inner) = (3, "&inner [x, x]".len());
    let nodes_of_outer = 3 + 2 * nodes_of_inner;
    let bytes_of_outer = "&outer [*inner, *inner]".len() + 2 * bytes_of_inner;
    let added_nodes = 2 * nodes_of_inner + 2 * nodes_of_outer;
    let added_source_bytes = 2 * bytes_of_inner + 2 * bytes_of_outer;
    similar_asserts::assert_eq!(
        actual: [expansion_of("use: *missing\n"), expansion_of(nested)],
        expected: [(0, 0, None), (added_nodes, added_source_bytes, None)]
    );
}

#[test]
fn the_first_alias_past_the_budget_passes_a_maximum_or_stands_inside_its_own_anchored_node() {
    let first_alias_past_the_budget = |anchored: &str, uses: usize| {
        let uses = vec!["*anchored"; uses].join(", ");
        expansion_of(&format!("[&anchored {anchored}, {uses}]\n")).2
    };
    let one_thousand_bytes = "x".repeat(1000 - "&anchored ".len());
    let uses_within_the_byte_budget = MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES / 1000;
    let second_to_last = Some(("*anchored".to_owned(), ", *anchored]\n".to_owned()));
    similar_asserts::assert_eq!(
        actual: [
            first_alias_past_the_budget("x", MAXIMUM_NODES_ADDED_BY_ALIASES),
            first_alias_past_the_budget("x", MAXIMUM_NODES_ADDED_BY_ALIASES + 2),
            first_alias_past_the_budget(&one_thousand_bytes, uses_within_the_byte_budget),
            first_alias_past_the_budget(&one_thousand_bytes, uses_within_the_byte_budget + 2),
        ],
        expected: [None, second_to_last.clone(), None, second_to_last]
    );
    let mut doubling_over_seventy_levels = "level-0: &level-0 [x, x]\n".to_owned();
    for level in 1..70 {
        let below = level - 1;
        let doubled = format!("level-{level}: &level-{level} [*level-{below}, *level-{below}]\n");
        doubling_over_seventy_levels.push_str(&doubled);
    }
    let (added_nodes, added_source_bytes, _) = expansion_of(&doubling_over_seventy_levels);
    let first_alias_inside_its_own_anchored_node = ("*own".to_owned(), ", *own]\n".to_owned());
    similar_asserts::assert_eq!(
        actual: ((added_nodes, added_source_bytes), expansion_of("&own [first, *own, *own]\n")),
        expected: (
            (usize::MAX, usize::MAX),
            (usize::MAX, usize::MAX, Some(first_alias_inside_its_own_anchored_node))
        )
    );
}
