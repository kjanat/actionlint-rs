use actionlint_yaml_syntax::{
    NodeKind, OmissionReason, ParseLimits, YamlStream, YamlSyntaxProblemKind, parse_yaml,
    parse_yaml_with_limits,
};
use indoc::indoc;

use crate::common::{codes, render_stream, slice, source};

fn parse_limited(
    input: &str,
    maximum_nesting_depth: usize,
    maximum_node_count: usize,
) -> YamlStream {
    parse_yaml_with_limits(
        &source(input),
        ParseLimits {
            maximum_nesting_depth,
            maximum_node_count,
        },
    )
}

fn rendered(parsed: &YamlStream) -> String {
    render_stream(parsed)
}

#[test]
fn default_limits_are_documented_values() {
    assert_eq!(
        ParseLimits::default(),
        ParseLimits {
            maximum_nesting_depth: 256,
            maximum_node_count: 200_000
        }
    );
}

#[test]
fn a_collection_beyond_the_depth_limit_is_omitted_and_parsing_continues() {
    let input = indoc! {r#"
        a:
          b:
            c: 1
          d: [1, [2, {e: f}]]
        g: 2
    "#};
    let parsed = parse_limited(input, 2, 1000);
    assert_eq!(
        rendered(&parsed),
        [
            "+STR",
            "+DOC",
            "+MAP",
            "=VAL :a",
            "+MAP",
            "=VAL :b",
            "=OMITTED NestingDepthLimitExceeded",
            "=VAL :d",
            "=OMITTED NestingDepthLimitExceeded",
            "-MAP",
            "=VAL :g",
            "=VAL :2",
            "-MAP",
            "-DOC",
            "-STR",
        ]
        .join("\n")
    );
    assert_eq!(
        codes(&parsed.syntax_problems),
        [
            "nesting-depth-limit-exceeded",
            "nesting-depth-limit-exceeded"
        ]
    );
    assert_eq!(
        parsed.reasons_for_incompleteness,
        [OmissionReason::NestingDepthLimitExceeded]
    );
    let text = source(input);
    assert_eq!(slice(&text, parsed.syntax_problems[0].span), "c: 1");
    assert_eq!(
        slice(&text, parsed.syntax_problems[1].span),
        "[1, [2, {e: f}]]"
    );
    assert_eq!(
        parsed.syntax_problems[0].kind,
        YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit: 2 }
    );
}

#[test]
fn skipped_collections_consume_their_properties_and_indentless_items() {
    let parsed = parse_limited(
        indoc! {r#"
        a:
        - &x
        - !t [y, &z {k: v}]
        - *x
        b: 1
    "#},
        1,
        1000,
    );
    assert_eq!(
        rendered(&parsed),
        indoc! {r#"
            +STR
            +DOC
            +MAP
            =VAL :a
            =OMITTED NestingDepthLimitExceeded
            =VAL :b
            =VAL :1
            -MAP
            -DOC
            -STR"#}
    );
    let parsed = parse_limited(
        indoc! {r#"
        a: &x !t [1]
        b: 2
    "#},
        1,
        1000,
    );
    assert_eq!(
        rendered(&parsed),
        indoc! {r#"
            +STR
            +DOC
            +MAP
            =VAL :a
            =OMITTED NestingDepthLimitExceeded
            =VAL :b
            =VAL :2
            -MAP
            -DOC
            -STR"#}
    );
    let parsed = parse_limited(
        indoc! {r#"
        - [a]
        - b
    "#},
        1,
        1000,
    );
    let sequence = parsed.documents[0].root.as_sequence().unwrap();
    assert!(matches!(
        sequence.items[0].kind,
        NodeKind::Omitted(OmissionReason::NestingDepthLimitExceeded)
    ));
    assert_eq!(sequence.items[1].as_scalar().unwrap().value, "b");
}

#[test]
fn exceeding_the_node_count_stops_the_parse_and_keeps_the_nodes_before_it() {
    let parsed = parse_limited(
        indoc! {r#"
        a: 1
        b: 2
        c: 3
        ---
        d
    "#},
        100,
        3,
    );
    assert_eq!(
        rendered(&parsed),
        indoc! {r#"
            +STR
            +DOC
            +MAP
            =VAL :a
            =VAL :1
            =VAL :b
            =VAL :2
            -MAP
            -DOC
            -STR"#}
    );
    assert_eq!(
        codes(&parsed.syntax_problems),
        ["node-count-limit-exceeded"]
    );
    assert_eq!(
        parsed.reasons_for_incompleteness,
        [OmissionReason::NodeCountLimitExceeded]
    );
    let parsed = parse_limited(
        indoc! {r#"
        a: 1
        b: 2
    "#},
        100,
        2,
    );
    assert_eq!(
        rendered(&parsed),
        indoc! {r#"
            +STR
            +DOC
            +MAP
            =VAL :a
            =VAL :1
            =VAL :b
            =OMITTED NodeCountLimitExceeded
            -MAP
            -DOC
            -STR"#}
    );
    for input in [
        "[a, b, c]",
        "{a: b, c: d}",
        indoc! {r#"
            - a
            - b
            - c"#},
        indoc! {r#"
            k:
            - a
            - b
            - c"#},
        "[a: b, c: d]",
        indoc! {r#"
            --- a
            --- b
            --- c"#},
    ] {
        let parsed = parse_limited(input, 100, 2);
        assert_eq!(
            codes(&parsed.syntax_problems),
            ["node-count-limit-exceeded"],
            "{input:?}"
        );
    }
}

#[test]
fn content_after_the_root_stops_at_the_node_count_limit() {
    let parsed = parse_limited("[a] [b] [c] [d]", 100, 3);
    assert_eq!(
        codes(&parsed.syntax_problems),
        ["content-after-document-root", "node-count-limit-exceeded"]
    );
}

fn nested_flow_sequences(depth: usize) -> String {
    format!("{}{}", "[".repeat(depth), "]".repeat(depth))
}

#[test]
fn default_depth_limit_parses_deep_input_on_a_small_stack() {
    let worker = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let within = parse_yaml(&source(&nested_flow_sequences(256)));
            let beyond = parse_yaml(&source(&nested_flow_sequences(20_000)));
            let block = parse_yaml(&source(&"- ".repeat(5_000)));
            (
                within.reasons_for_incompleteness.is_empty(),
                codes(&beyond.syntax_problems),
                block.reasons_for_incompleteness.is_empty(),
            )
        })
        .unwrap();
    let (within_is_complete, beyond_codes, block_is_complete) = worker.join().unwrap();
    assert!(within_is_complete);
    assert_eq!(beyond_codes, ["nesting-depth-limit-exceeded"]);
    assert!(!block_is_complete);
}

#[test]
fn a_misindented_mapping_beyond_the_depth_limit_is_dropped() {
    let parsed = parse_limited(
        indoc! {r#"
        a:
            b: 1
          c: 2
        d: 3
    "#},
        1,
        1000,
    );
    assert_eq!(
        rendered(&parsed),
        indoc! {r#"
            +STR
            +DOC
            +MAP
            =VAL :a
            =OMITTED NestingDepthLimitExceeded
            =VAL :d
            =VAL :3
            -MAP
            -DOC
            -STR"#}
    );
    assert_eq!(
        codes(&parsed.syntax_problems),
        [
            "nesting-depth-limit-exceeded",
            "bad-indentation",
            "nesting-depth-limit-exceeded"
        ]
    );
}

#[test]
fn a_skipped_indentless_sequence_stops_at_the_end_of_its_mapping() {
    let parsed = parse_limited(
        indoc! {r#"
        k:
          a:
          - &x
        z: 1
    "#},
        2,
        1000,
    );
    assert_eq!(
        rendered(&parsed),
        indoc! {r#"
            +STR
            +DOC
            +MAP
            =VAL :k
            +MAP
            =VAL :a
            =OMITTED NestingDepthLimitExceeded
            -MAP
            =VAL :z
            =VAL :1
            -MAP
            -DOC
            -STR"#}
    );
}
