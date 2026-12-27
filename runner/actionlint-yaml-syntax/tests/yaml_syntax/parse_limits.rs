use actionlint_yaml_syntax::OmissionReason;
use actionlint_yaml_syntax::ParseLimits;
use actionlint_yaml_syntax::YamlStream;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::parse_yaml;
use actionlint_yaml_syntax::parse_yaml_with_limits;
use indoc::indoc;

use crate::common::codes;
use crate::common::render_stream;
use crate::common::slice;
use crate::common::source;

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
    similar_asserts::assert_eq!(
        actual: ParseLimits::default(),
        expected: ParseLimits {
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
    similar_asserts::assert_eq!(
        actual: rendered(&parsed),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: codes(&parsed.syntax_problems),
        expected: [
            "nesting-depth-limit-exceeded",
            "nesting-depth-limit-exceeded"
        ]
    );
    similar_asserts::assert_eq!(
        actual: parsed.reasons_for_incompleteness,
        expected: [OmissionReason::NestingDepthLimitExceeded]
    );
    let text = source(input);
    similar_asserts::assert_eq!(actual: slice(&text, parsed.syntax_problems[0].span), expected: "c: 1");
    similar_asserts::assert_eq!(
        actual: slice(&text, parsed.syntax_problems[1].span),
        expected: "[1, [2, {e: f}]]"
    );
    similar_asserts::assert_eq!(
        actual: parsed.syntax_problems[0].kind,
        expected: YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit: 2 }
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
    similar_asserts::assert_eq!(
        actual: rendered(&parsed),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(
        actual: rendered(&parsed),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(
        actual: rendered(&parsed),
        expected: indoc! {r#"
            +STR
            +DOC
            +SEQ
            =OMITTED NestingDepthLimitExceeded
            =VAL :b
            -SEQ
            -DOC
            -STR"#}
    );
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
    similar_asserts::assert_eq!(
        actual: rendered(&parsed),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(
        actual: codes(&parsed.syntax_problems),
        expected: ["node-count-limit-exceeded"]
    );
    similar_asserts::assert_eq!(
        actual: parsed.reasons_for_incompleteness,
        expected: [OmissionReason::NodeCountLimitExceeded]
    );
    let parsed = parse_limited(
        indoc! {r#"
        a: 1
        b: 2
    "#},
        100,
        2,
    );
    similar_asserts::assert_eq!(
        actual: rendered(&parsed),
        expected: indoc! {r#"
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
        similar_asserts::assert_eq!(
            actual: codes(&parsed.syntax_problems),
            expected: ["node-count-limit-exceeded"],
            "{input:?}"
        );
    }
}

#[test]
fn content_after_the_root_stops_at_the_node_count_limit() {
    let parsed = parse_limited("[a] [b] [c] [d]", 100, 3);
    similar_asserts::assert_eq!(
        actual: codes(&parsed.syntax_problems),
        expected: ["content-after-document-root", "node-count-limit-exceeded"]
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
                within.reasons_for_incompleteness,
                codes(&beyond.syntax_problems),
                block.reasons_for_incompleteness,
            )
        })
        .unwrap();
    let (within_reasons, beyond_codes, block_reasons) = worker.join().unwrap();
    similar_asserts::assert_eq!(actual: within_reasons, expected: Vec::<OmissionReason>::new());
    similar_asserts::assert_eq!(actual: beyond_codes, expected: ["nesting-depth-limit-exceeded"]);
    similar_asserts::assert_eq!(
        actual: block_reasons,
        expected: [OmissionReason::NestingDepthLimitExceeded]
    );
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
    similar_asserts::assert_eq!(
        actual: rendered(&parsed),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(
        actual: codes(&parsed.syntax_problems),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: rendered(&parsed),
        expected: indoc! {r#"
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
