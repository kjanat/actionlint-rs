use indoc::indoc;

use actionlint_yaml_syntax::MappingKeyOrigin;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::YamlTokenCategory;

use crate::common::codes;
use crate::common::events_with_diagnostics;
use crate::common::first_root;
use crate::common::parse;
use crate::common::render_stream;
use crate::common::slice;

fn assert_recovers(input: &str, expected_codes: &[&str], expected_events: &[&str]) {
    let (rendered, codes) = events_with_diagnostics(input);
    similar_asserts::assert_eq!(actual: codes, expected: expected_codes, "input: {input:?}\n{rendered}");
    let mut lines = vec!["+STR"];
    lines.extend_from_slice(expected_events);
    lines.push("-STR");
    similar_asserts::assert_eq!(actual: rendered, expected: lines.join("\n"), "input: {input:?}");
}

fn assert_codes(input: &str, expected_codes: &[&str]) {
    let (rendered, codes) = events_with_diagnostics(input);
    similar_asserts::assert_eq!(actual: codes, expected: expected_codes, "input: {input:?}\n{rendered}");
}

#[test]
fn an_unterminated_quoted_scalar_ends_at_a_less_indented_line() {
    assert_recovers(
        indoc! {r#"
            run: "echo hi
            other: x
        "#},
        &["unterminated-quoted-scalar"],
        &[
            "+DOC",
            "+MAP",
            "=VAL :run",
            "=VAL \"echo hi",
            "=VAL :other",
            "=VAL :x",
            "-MAP",
            "-DOC",
        ],
    );
    assert_recovers(
        indoc! {r#"
            run: 'echo ''hi''
            other: x
        "#},
        &["unterminated-quoted-scalar"],
        &[
            "+DOC",
            "+MAP",
            "=VAL :run",
            "=VAL 'echo 'hi'",
            "=VAL :other",
            "=VAL :x",
            "-MAP",
            "-DOC",
        ],
    );
    assert_recovers(
        indoc! {r#"
            run: "a
            ''
            other: x
        "#},
        &[
            "unterminated-quoted-scalar",
            "missing-mapping-value-indicator",
        ],
        &[
            "+DOC",
            "+MAP",
            "=VAL :run",
            "=VAL \"a",
            "=VAL '",
            "=VAL :",
            "=VAL :other",
            "=VAL :x",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn an_unterminated_quoted_scalar_ends_at_a_document_marker_or_the_end() {
    assert_recovers(
        indoc! {r#"
            "a
            ---
            b"#},
        &["unterminated-quoted-scalar"],
        &["+DOC", "=VAL \"a", "-DOC", "+DOC ---", "=VAL :b", "-DOC"],
    );
    assert_recovers(
        "'a b",
        &["unterminated-quoted-scalar"],
        &["+DOC", "=VAL 'a b", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            a: "x\
            b: 1
        "#},
        &["unterminated-quoted-scalar"],
        &[
            "+DOC", "+MAP", "=VAL :a", "=VAL \"x", "=VAL :b", "=VAL :1", "-MAP", "-DOC",
        ],
    );
}

#[test]
fn a_closing_quote_at_the_parent_indentation_is_accepted() {
    assert_recovers(
        indoc! {r#"
            key: "a
            "
        "#},
        &[],
        &["+DOC", "+MAP", "=VAL :key", "=VAL \"a ", "-MAP", "-DOC"],
    );
}

#[test]
fn a_quoted_line_at_the_parent_indentation_continues_the_scalar() {
    assert_recovers(
        indoc! {r#"
            a: "x
            \t"
        "#},
        &[],
        &["+DOC", "+MAP", "=VAL :a", "=VAL \"x \\t", "-MAP", "-DOC"],
    );
    let (source, stream, _) = parse(indoc! {r#"
        a: "x
        \t"
    "#});
    let kinds: Vec<_> = stream
        .syntax_problems
        .iter()
        .map(|problem| (problem.kind.clone(), slice(&source, problem.span)))
        .collect();
    similar_asserts::assert_eq!(
        actual: kinds,
        expected: [(YamlSyntaxProblemKind::FlowContentLineNotIndented, "\\")]
    );
}

#[test]
fn tabs_in_indentation_are_reported_and_skipped() {
    assert_recovers(
        concat!("a:\n", "\tb: c\n",),
        &["tab-in-indentation"],
        &[
            "+DOC", "+MAP", "=VAL :a", "+MAP", "=VAL :b", "=VAL :c", "-MAP", "-MAP", "-DOC",
        ],
    );
    let (_, codes) = events_with_diagnostics(concat!("k: |\n", "  a\n", " \tb\n",));
    similar_asserts::assert_eq!(actual: codes[0], expected: "tab-in-indentation");
    assert_recovers(
        concat!("k: |\n", "  a\n", "\t\n", "  b\n",),
        &["tab-in-indentation"],
        &["+DOC", "+MAP", "=VAL :k", r"=VAL |a\n\nb\n", "-MAP", "-DOC"],
    );
    assert_recovers(
        concat!("[a,\n", "\tb]",),
        &[],
        &["+DOC", "+SEQ []", "=VAL :a", "=VAL :b", "-SEQ", "-DOC"],
    );
    assert_recovers(
        concat!("a:\n", "\t# only a comment\n", "b: 1",),
        &["tab-in-indentation"],
        &[
            "+DOC", "+MAP", "=VAL :a", "=VAL :", "=VAL :b", "=VAL :1", "-MAP", "-DOC",
        ],
    );
}

#[test]
fn reserved_and_misplaced_indicators_start_a_plain_scalar() {
    assert_recovers(
        "k: @foo\n",
        &["unexpected-character"],
        &["+DOC", "+MAP", "=VAL :k", "=VAL :@foo", "-MAP", "-DOC"],
    );
    assert_recovers(
        "k: `x`",
        &["unexpected-character"],
        &["+DOC", "+MAP", "=VAL :k", "=VAL :`x`", "-MAP", "-DOC"],
    );
    assert_recovers(
        "k: %x",
        &["unexpected-character"],
        &["+DOC", "+MAP", "=VAL :k", "=VAL :%x", "-MAP", "-DOC"],
    );
    assert_recovers(
        "[|, >]",
        &["unexpected-character", "unexpected-character"],
        &["+DOC", "+SEQ []", "=VAL :|", "=VAL :>", "-SEQ", "-DOC"],
    );
    assert_recovers(
        "- , a",
        &["unexpected-character"],
        &["+DOC", "+SEQ", "=VAL :, a", "-SEQ", "-DOC"],
    );
}

#[test]
fn a_comment_without_whitespace_before_it_is_a_comment_for_github() {
    assert_recovers(
        "k: \"a\"#b",
        &[],
        &["+DOC", "+MAP", "=VAL :k", "=VAL \"a", "-MAP", "-DOC"],
    );
    let (source, stream, _) = parse("k: \"a\"#b");
    similar_asserts::assert_eq!(actual: slice(&source, stream.comments[0].span), expected: "#b");
    let problems: Vec<_> = stream
        .syntax_problems
        .iter()
        .map(|problem| (problem.kind.clone(), slice(&source, problem.span)))
        .collect();
    similar_asserts::assert_eq!(
        actual: problems,
        expected: [(
            YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
            "#"
        )]
    );
}

#[test]
fn indicators_in_the_wrong_context_are_reported_and_skipped() {
    assert_recovers(
        "a: b: c",
        &["mapping-value-not-allowed"],
        &[
            "+DOC", "+MAP", "=VAL :a", "=VAL :b", "=VAL :", "=VAL :c", "-MAP", "-DOC",
        ],
    );
    assert_recovers(
        "a: ? b",
        &["mapping-key-not-allowed"],
        &["+DOC", "+MAP", "=VAL :a", "=VAL :b", "-MAP", "-DOC"],
    );
    assert_recovers(
        "a: - b",
        &["sequence-entry-not-allowed"],
        &["+DOC", "+MAP", "=VAL :a", "=VAL :b", "-MAP", "-DOC"],
    );
    assert_recovers(
        "[- a]",
        &["sequence-entry-not-allowed"],
        &["+DOC", "+SEQ []", "=VAL :a", "-SEQ", "-DOC"],
    );
}

#[test]
fn an_unclosed_flow_collection_runs_to_the_end_of_the_document() {
    assert_recovers(
        indoc! {r#"
            a: [b, c
            d: e
        "#},
        &[
            "unterminated-flow-collection",
            "missing-flow-entry-separator",
        ],
        &[
            "+DOC",
            "+MAP",
            "=VAL :a",
            "+SEQ []",
            "=VAL :b",
            "=VAL :c d",
            "+MAP {}",
            "=VAL :",
            "=VAL :e",
            "-MAP",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
    assert_recovers(
        indoc! {r#"
            a: {b: [c
            d: e
        "#},
        &[
            "unterminated-flow-collection",
            "unterminated-flow-collection",
            "missing-flow-entry-separator",
        ],
        &[
            "+DOC",
            "+MAP",
            "=VAL :a",
            "+MAP {}",
            "=VAL :b",
            "+SEQ []",
            "=VAL :c d",
            "+MAP {}",
            "=VAL :",
            "=VAL :e",
            "-MAP",
            "-SEQ",
            "-MAP",
            "-MAP",
            "-DOC",
        ],
    );
    assert_recovers(
        "[a, b",
        &["unterminated-flow-collection"],
        &["+DOC", "+SEQ []", "=VAL :a", "=VAL :b", "-SEQ", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            [a
            ---
            b"#},
        &["unterminated-flow-collection"],
        &[
            "+DOC", "+SEQ []", "=VAL :a", "-SEQ", "-DOC", "+DOC ---", "=VAL :b", "-DOC",
        ],
    );
    assert_recovers(
        indoc! {r#"
            branches: [
              main
            ]
        "#},
        &[],
        &[
            "+DOC",
            "+MAP",
            "=VAL :branches",
            "+SEQ []",
            "=VAL :main",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn stray_and_mismatched_closing_brackets() {
    assert_recovers(
        "a: ]\n",
        &["unmatched-flow-collection-end"],
        &["+DOC", "+MAP", "=VAL :a", "=VAL :", "-MAP", "-DOC"],
    );
    assert_recovers(
        "a: }\n",
        &["unmatched-flow-collection-end"],
        &["+DOC", "+MAP", "=VAL :a", "=VAL :", "-MAP", "-DOC"],
    );
    assert_recovers(
        "[a}",
        &["mismatched-flow-collection-end"],
        &["+DOC", "+SEQ []", "=VAL :a", "-SEQ", "-DOC"],
    );
    assert_recovers(
        "{a: b]",
        &["mismatched-flow-collection-end"],
        &["+DOC", "+MAP {}", "=VAL :a", "=VAL :b", "-MAP", "-DOC"],
    );
}

#[test]
fn invalid_block_scalar_headers_keep_the_content() {
    assert_recovers(
        indoc! {r#"
            k: |0
              a
        "#},
        &["invalid-block-scalar-header"],
        &["+DOC", "+MAP", "=VAL :k", r"=VAL |a\n", "-MAP", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            k: >x
              a
        "#},
        &["invalid-block-scalar-header"],
        &["+DOC", "+MAP", "=VAL :k", r"=VAL >a\n", "-MAP", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            k: |+- # c
              a
        "#},
        &["invalid-block-scalar-header"],
        &["+DOC", "+MAP", "=VAL :k", r"=VAL |a\n", "-MAP", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            k: |2-
               a
        "#},
        &[],
        &["+DOC", "+MAP", "=VAL :k", "=VAL | a", "-MAP", "-DOC"],
    );
}

#[test]
fn invalid_directives_are_reported_and_dropped() {
    for input in [
        indoc! {r#"
            %YAML
            ---
            a"#},
        indoc! {r#"
            %YAML 1
            ---
            a"#},
        indoc! {r#"
            %YAML a.b
            ---
            a"#},
        indoc! {r#"
            %YAML 1.
            ---
            a"#},
        indoc! {r#"
            %YAML 99999999999.1
            ---
            a"#},
        indoc! {r#"
            %YAML 1.99999999999
            ---
            a"#},
        indoc! {r#"
            %YAML 1.2 extra
            ---
            a"#},
        indoc! {r#"
            %TAG
            ---
            a"#},
        indoc! {r#"
            %TAG !x prefix
            ---
            a"#},
        indoc! {r#"
            %TAG !e!
            ---
            a"#},
        concat!("%TAG ! \n", "---\n", "a",),
        indoc! {r#"
            %
            ---
            a"#},
    ] {
        assert_recovers(
            input,
            &["invalid-directive"],
            &["+DOC ---", "=VAL :a", "-DOC"],
        );
    }
}

#[test]
fn empty_anchor_and_alias_names_are_reported() {
    assert_recovers("& a", &["empty-anchor-name"], &["+DOC", "=VAL :a", "-DOC"]);
    assert_recovers(
        "a: *\n",
        &["empty-alias-name"],
        &["+DOC", "+MAP", "=VAL :a", "=VAL :", "-MAP", "-DOC"],
    );
}

#[test]
fn invalid_tags_are_reported_and_kept() {
    assert_recovers(
        "!! a",
        &["invalid-tag"],
        &["+DOC", "=VAL <tag:yaml.org,2002:> :a", "-DOC"],
    );
    assert_recovers("!<> a", &["invalid-tag"], &["+DOC", "=VAL <> :a", "-DOC"]);
    assert_recovers(
        "!foo\"bar\" a",
        &["invalid-tag"],
        &["+DOC", "=VAL <!foo> :a", "-DOC"],
    );
    assert_recovers(
        "!<tag:x a",
        &["unterminated-verbatim-tag"],
        &["+DOC", "=VAL <tag:x> :a", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            %TAG !e! tag:example.com,2000:
            ---
            !e! a"#},
        &["invalid-tag"],
        &["+DOC ---", "=VAL <tag:example.com,2000:> :a", "-DOC"],
    );
}

#[test]
fn a_less_indented_mapping_joins_its_parent() {
    assert_recovers(
        indoc! {r#"
            a:
                b: 1
              c: 2
        "#},
        &["bad-indentation"],
        &[
            "+DOC", "+MAP", "=VAL :a", "+MAP", "=VAL :b", "=VAL :1", "-MAP", "=VAL :c", "=VAL :2",
            "-MAP", "-DOC",
        ],
    );
    assert_recovers(
        indoc! {r#"
            a: 1
            - b
            c: 2
        "#},
        &["unexpected-token", "missing-mapping-value-indicator"],
        &[
            "+DOC", "+MAP", "=VAL :a", "=VAL :1", "=VAL :b", "=VAL :", "=VAL :c", "=VAL :2",
            "-MAP", "-DOC",
        ],
    );
}

#[test]
fn missing_indicators_keep_the_node() {
    assert_recovers(
        indoc! {r#"
            a: 1
            b
            c: 2
        "#},
        &["missing-mapping-value-indicator"],
        &[
            "+DOC", "+MAP", "=VAL :a", "=VAL :1", "=VAL :b", "=VAL :", "=VAL :c", "=VAL :2",
            "-MAP", "-DOC",
        ],
    );
    assert_recovers(
        indoc! {r#"
            - a
            b
        "#},
        &["missing-sequence-entry-indicator"],
        &["+DOC", "+SEQ", "=VAL :a", "=VAL :b", "-SEQ", "-DOC"],
    );
    assert_recovers(
        "[a, \"b\" c]",
        &["missing-flow-entry-separator"],
        &[
            "+DOC", "+SEQ []", "=VAL :a", "=VAL \"b", "=VAL :c", "-SEQ", "-DOC",
        ],
    );
    assert_recovers(
        "{a: 1 [b]: 2}",
        &["missing-flow-entry-separator"],
        &[
            "+DOC", "+MAP {}", "=VAL :a", "=VAL :1", "+SEQ []", "=VAL :b", "-SEQ", "=VAL :2",
            "-MAP", "-DOC",
        ],
    );
}

#[test]
fn unexpected_tokens_are_reported_and_skipped() {
    assert_recovers(
        "[a, , b]",
        &["unexpected-token"],
        &["+DOC", "+SEQ []", "=VAL :a", "=VAL :b", "-SEQ", "-DOC"],
    );
    assert_recovers(
        "{, a: b}",
        &["unexpected-token"],
        &["+DOC", "+MAP {}", "=VAL :a", "=VAL :b", "-MAP", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            - a
            ? b
        "#},
        &["unexpected-token", "missing-sequence-entry-indicator"],
        &["+DOC", "+SEQ", "=VAL :a", "=VAL :b", "-SEQ", "-DOC"],
    );
    let (_, stream, problems) = parse("[a, , b]");
    similar_asserts::assert_eq!(
        actual: problems[0].kind,
        expected: YamlSyntaxProblemKind::UnexpectedToken {
            found: YamlTokenCategory::FlowEntry
        }
    );
    similar_asserts::assert_eq!(actual: stream.documents.len(), expected: 1);
}

#[test]
fn content_after_the_root_node_is_reported_once() {
    for (input, expected_events) in [
        (
            "\"a\" \"b\" \"c\"",
            ["+STR", "+DOC", "=VAL \"a", "-DOC", "-STR"].as_slice(),
        ),
        (
            "[a] b",
            &["+STR", "+DOC", "+SEQ []", "=VAL :a", "-SEQ", "-DOC", "-STR"],
        ),
        (
            "[a] [b]",
            &["+STR", "+DOC", "+SEQ []", "=VAL :a", "-SEQ", "-DOC", "-STR"],
        ),
    ] {
        let (_, stream, _) = parse(input);
        similar_asserts::assert_eq!(
            actual: (codes(&stream.syntax_problems), render_stream(&stream)),
            expected: (
                vec!["content-after-document-root".to_owned()],
                expected_events.join("\n")
            ),
            "input: {input:?}"
        );
    }
}

#[test]
fn anchor_and_alias_problems() {
    assert_recovers(
        "a: *x",
        &["undefined-alias"],
        &["+DOC", "+MAP", "=VAL :a", "=ALI *x", "-MAP", "-DOC"],
    );
    assert_codes(
        indoc! {r#"
            a: &x 1
            b: &x 2
            c: *x"#},
        &["unused-anchor", "duplicate-anchor"],
    );
    assert_codes("a: &x 1", &["unused-anchor"]);
    assert_codes(
        indoc! {r#"
        a: &x 1
        b: !t *x"#},
        &["alias-with-properties"],
    );
    assert_codes(
        indoc! {r#"
        a: &x &y 1
        b: *x"#},
        &["duplicate-node-property"],
    );
    assert_codes("a: !t !u 1", &["duplicate-node-property"]);
    let (_, _, problems) = parse(indoc! {r#"
        a: &x 1
        b: &x 2
        c: *x"#});
    similar_asserts::assert_eq!(
        actual: problems[0].kind,
        expected: YamlSyntaxProblemKind::UnusedAnchor {
            name: "x".to_owned()
        }
    );
    similar_asserts::assert_eq!(
        actual: problems[1].kind,
        expected: YamlSyntaxProblemKind::DuplicateAnchor {
            name: "x".to_owned()
        }
    );
}

#[test]
fn directive_problems() {
    assert_recovers(
        indoc! {r#"
            %YAML 1.2
            %YAML 1.1
            ---
            foo"#},
        &["unsupported-yaml-version", "duplicate-yaml-directive"],
        &["+DOC ---", "=VAL :foo", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            %YAML 2.0
            ---
            foo"#},
        &["unsupported-yaml-version"],
        &["+DOC ---", "=VAL :foo", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            %YAML 1.1
            foo"#},
        &["directive-without-document-start"],
        &["+DOC", "=VAL :foo", "-DOC"],
    );
    assert_recovers(
        "!e!foo bar",
        &["undefined-tag-handle"],
        &["+DOC", "=VAL <!e!foo> :bar", "-DOC"],
    );
    assert_recovers(
        indoc! {r#"
            %TAG ! !foo
            %TAG ! !foo
            ---
            bar"#},
        &["duplicate-tag-directive"],
        &["+DOC ---", "=VAL :bar", "-DOC"],
    );
}

#[test]
fn problems_point_at_the_problem() {
    let (source, _, problems) = parse(indoc! {r#"
        a: [b
        c: *missing
    "#});
    let spans: Vec<_> = problems
        .iter()
        .map(|problem| slice(&source, problem.span))
        .collect();
    similar_asserts::assert_eq!(actual: spans, expected: ["[", ":", "*missing"]);
}

#[test]
fn a_doubled_single_quote_at_the_parent_indentation_ends_the_scalar() {
    assert_recovers(
        indoc! {r#"
            a: 'x
            ''
            b: 1
        "#},
        &[
            "unterminated-quoted-scalar",
            "missing-mapping-value-indicator",
        ],
        &[
            "+DOC", "+MAP", "=VAL :a", "=VAL 'x", "=VAL '", "=VAL :", "=VAL :b", "=VAL :1", "-MAP",
            "-DOC",
        ],
    );
}

fn key_origins_and_problem_kinds(
    input: &str,
) -> (Vec<MappingKeyOrigin>, Vec<YamlSyntaxProblemKind>) {
    let (_, stream, problems) = parse(input);
    let origins = first_root(&stream)
        .as_mapping()
        .unwrap()
        .entries
        .iter()
        .map(|entry| entry.key_origin)
        .collect();
    let kinds = problems.into_iter().map(|problem| problem.kind).collect();
    (origins, kinds)
}

#[test]
fn a_key_the_parser_supplies_for_a_value_indicator_without_a_key_is_marked_as_recovery() {
    similar_asserts::assert_eq!(
        actual: key_origins_and_problem_kinds(indoc! {"
            a: 1
            : 2
        "}),
        expected: (
            vec![
                MappingKeyOrigin::WrittenInTheSource,
                MappingKeyOrigin::SuppliedByErrorRecovery,
            ],
            vec![YamlSyntaxProblemKind::ValueIndicatorWithoutKey],
        )
    );
    similar_asserts::assert_eq!(
        actual: key_origins_and_problem_kinds("if: ${{ a == 'b: c' }}\n"),
        expected: (
            vec![
                MappingKeyOrigin::WrittenInTheSource,
                MappingKeyOrigin::SuppliedByErrorRecovery,
            ],
            vec![YamlSyntaxProblemKind::MappingValueNotAllowed],
        )
    );
}

#[test]
fn an_empty_key_the_author_wrote_is_marked_as_written_in_the_source() {
    similar_asserts::assert_eq!(
        actual: key_origins_and_problem_kinds(indoc! {"
            ?
            : 1
            '': 2
        "}),
        expected: (
            vec![
                MappingKeyOrigin::WrittenInTheSource,
                MappingKeyOrigin::WrittenInTheSource,
            ],
            vec![],
        )
    );
}

fn problems_with_misread_text(input: &str) -> Vec<(String, String, Option<String>)> {
    let (source, _, problems) = parse(input);
    problems
        .iter()
        .map(|problem| {
            (
                codes(std::slice::from_ref(problem)).concat(),
                slice(&source, problem.span).to_owned(),
                problem
                    .misread_text()
                    .map(|misread| slice(&source, misread).to_owned()),
            )
        })
        .collect()
}

#[test]
fn a_quote_inside_the_text_of_a_quoted_scalar_closes_it_and_takes_the_problems_of_the_rest_of_its_line()
 {
    let misread = |cause: &str, text: &str| {
        vec![(
            "quote-closes-scalar-inside-its-text".to_owned(),
            cause.to_owned(),
            Some(text.to_owned()),
        )]
    };
    let cases = [
        (
            indoc! {r#"
                run: 'echo ${{ a == 'b' }}'
                other: x
            "#},
            misread("'", "'echo ${{ a == 'b' }}'"),
        ),
        (
            indoc! {r#"
                run: "say "hi" now"
                other: x
            "#},
            misread("\"", r#""say "hi" now""#),
        ),
    ];
    for (input, expected) in cases {
        similar_asserts::assert_eq!(
            actual: problems_with_misread_text(input),
            expected: expected,
            "{input:?}"
        );
    }
}

#[test]
fn a_closing_quote_before_a_separator_an_indicator_or_a_comment_ends_the_scalar_where_yaml_reads_it()
 {
    let inputs = [
        "'a': b\n",
        "x: ['a', 'b']\n",
        "x: {'a': 'b'}\n",
        "x: 'a' # note\n",
        "x: 'a'\n",
    ];
    let inputs_with_problems: Vec<&str> = inputs
        .into_iter()
        .filter(|input| !problems_with_misread_text(input).is_empty())
        .collect();
    similar_asserts::assert_eq!(actual: inputs_with_problems, expected: Vec::<&str>::new());
}
