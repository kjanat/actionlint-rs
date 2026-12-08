use actionlint_source_text::{ByteOffset, Span};

use actionlint_yaml_syntax::{YamlSyntaxProblem, YamlSyntaxProblemKind, YamlTokenCategory};

use crate::common::{events_with_diagnostics, parse, slice};

fn assert_recovers(input: &str, expected_codes: &[&str], expected_events: &[&str]) {
    let (rendered, codes) = events_with_diagnostics(input);
    assert_eq!(codes, expected_codes, "input: {input:?}\n{rendered}");
    let mut lines = vec!["+STR"];
    lines.extend_from_slice(expected_events);
    lines.push("-STR");
    assert_eq!(rendered, lines.join("\n"), "input: {input:?}");
}

fn assert_codes(input: &str, expected_codes: &[&str]) {
    let (rendered, codes) = events_with_diagnostics(input);
    assert_eq!(codes, expected_codes, "input: {input:?}\n{rendered}");
}

#[test]
fn an_unterminated_quoted_scalar_ends_at_a_less_indented_line() {
    assert_recovers(
        "run: \"echo hi\nother: x\n",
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
        "run: 'echo ''hi''\nother: x\n",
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
        "run: \"a\n''\nother: x\n",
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
        "\"a\n---\nb",
        &["unterminated-quoted-scalar"],
        &["+DOC", "=VAL \"a", "-DOC", "+DOC ---", "=VAL :b", "-DOC"],
    );
    assert_recovers(
        "'a b",
        &["unterminated-quoted-scalar"],
        &["+DOC", "=VAL 'a b", "-DOC"],
    );
    assert_recovers(
        "a: \"x\\\nb: 1\n",
        &["unterminated-quoted-scalar"],
        &[
            "+DOC", "+MAP", "=VAL :a", "=VAL \"x", "=VAL :b", "=VAL :1", "-MAP", "-DOC",
        ],
    );
}

#[test]
fn a_closing_quote_at_the_parent_indentation_is_accepted() {
    assert_recovers(
        "key: \"a\n\"\n",
        &[],
        &["+DOC", "+MAP", "=VAL :key", "=VAL \"a ", "-MAP", "-DOC"],
    );
}

#[test]
fn a_quoted_line_at_the_parent_indentation_continues_the_scalar() {
    assert_recovers(
        "a: \"x\n\\t\"\n",
        &[],
        &["+DOC", "+MAP", "=VAL :a", "=VAL \"x \\t", "-MAP", "-DOC"],
    );
    let (source, stream, _) = parse("a: \"x\n\\t\"\n");
    let kinds: Vec<_> = stream
        .syntax_problems
        .iter()
        .map(|problem| (problem.kind.clone(), slice(&source, problem.span)))
        .collect();
    assert_eq!(
        kinds,
        [(YamlSyntaxProblemKind::FlowContentLineNotIndented, "\\")]
    );
}

#[test]
fn tabs_in_indentation_are_reported_and_skipped() {
    assert_recovers(
        "a:\n\tb: c\n",
        &["tab-in-indentation"],
        &[
            "+DOC", "+MAP", "=VAL :a", "+MAP", "=VAL :b", "=VAL :c", "-MAP", "-MAP", "-DOC",
        ],
    );
    let (_, codes) = events_with_diagnostics("k: |\n  a\n \tb\n");
    assert_eq!(codes[0], "tab-in-indentation");
    assert_recovers(
        "k: |\n  a\n\t\n  b\n",
        &["tab-in-indentation"],
        &["+DOC", "+MAP", "=VAL :k", r"=VAL |a\n\nb\n", "-MAP", "-DOC"],
    );
    assert_recovers(
        "[a,\n\tb]",
        &[],
        &["+DOC", "+SEQ []", "=VAL :a", "=VAL :b", "-SEQ", "-DOC"],
    );
    assert_recovers(
        "a:\n\t# only a comment\nb: 1",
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
    assert_eq!(slice(&source, stream.comments[0].span), "#b");
    assert_eq!(
        stream.syntax_problems,
        [YamlSyntaxProblem {
            span: Span::new(ByteOffset::new(6), ByteOffset::new(7)).unwrap(),
            kind: YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
        }]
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
        "a: [b, c\nd: e\n",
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
        "a: {b: [c\nd: e\n",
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
        "[a\n---\nb",
        &["unterminated-flow-collection"],
        &[
            "+DOC", "+SEQ []", "=VAL :a", "-SEQ", "-DOC", "+DOC ---", "=VAL :b", "-DOC",
        ],
    );
    assert_recovers(
        "branches: [\n  main\n]\n",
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
        "k: |0\n  a\n",
        &["invalid-block-scalar-header"],
        &["+DOC", "+MAP", "=VAL :k", r"=VAL |a\n", "-MAP", "-DOC"],
    );
    assert_recovers(
        "k: >x\n  a\n",
        &["invalid-block-scalar-header"],
        &["+DOC", "+MAP", "=VAL :k", r"=VAL >a\n", "-MAP", "-DOC"],
    );
    assert_recovers(
        "k: |+- # c\n  a\n",
        &["invalid-block-scalar-header"],
        &["+DOC", "+MAP", "=VAL :k", r"=VAL |a\n", "-MAP", "-DOC"],
    );
    assert_recovers(
        "k: |2-\n   a\n",
        &[],
        &["+DOC", "+MAP", "=VAL :k", "=VAL | a", "-MAP", "-DOC"],
    );
}

#[test]
fn invalid_directives_are_reported_and_dropped() {
    for input in [
        "%YAML\n---\na",
        "%YAML 1\n---\na",
        "%YAML a.b\n---\na",
        "%YAML 1.\n---\na",
        "%YAML 99999999999.1\n---\na",
        "%YAML 1.99999999999\n---\na",
        "%YAML 1.2 extra\n---\na",
        "%TAG\n---\na",
        "%TAG !x prefix\n---\na",
        "%TAG !e!\n---\na",
        "%TAG ! \n---\na",
        "%\n---\na",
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
        "%TAG !e! tag:example.com,2000:\n---\n!e! a",
        &["invalid-tag"],
        &["+DOC ---", "=VAL <tag:example.com,2000:> :a", "-DOC"],
    );
}

#[test]
fn a_less_indented_mapping_joins_its_parent() {
    assert_recovers(
        "a:\n    b: 1\n  c: 2\n",
        &["bad-indentation"],
        &[
            "+DOC", "+MAP", "=VAL :a", "+MAP", "=VAL :b", "=VAL :1", "-MAP", "=VAL :c", "=VAL :2",
            "-MAP", "-DOC",
        ],
    );
    assert_recovers(
        "a: 1\n- b\nc: 2\n",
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
        "a: 1\nb\nc: 2\n",
        &["missing-mapping-value-indicator"],
        &[
            "+DOC", "+MAP", "=VAL :a", "=VAL :1", "=VAL :b", "=VAL :", "=VAL :c", "=VAL :2",
            "-MAP", "-DOC",
        ],
    );
    assert_recovers(
        "- a\nb\n",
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
        "- a\n? b\n",
        &["unexpected-token", "missing-sequence-entry-indicator"],
        &["+DOC", "+SEQ", "=VAL :a", "=VAL :b", "-SEQ", "-DOC"],
    );
    let (_, stream, problems) = parse("[a, , b]");
    assert_eq!(
        problems[0].kind,
        YamlSyntaxProblemKind::UnexpectedToken {
            found: YamlTokenCategory::FlowEntry
        }
    );
    assert_eq!(stream.documents.len(), 1);
}

#[test]
fn content_after_the_root_node_is_reported_once() {
    assert_recovers(
        "\"a\" \"b\" \"c\"",
        &["content-after-document-root"],
        &["+DOC", "=VAL \"a", "-DOC"],
    );
    assert_recovers(
        "[a] b",
        &["content-after-document-root"],
        &["+DOC", "+SEQ []", "=VAL :a", "-SEQ", "-DOC"],
    );
    assert_recovers(
        "[a] [b]",
        &["content-after-document-root"],
        &["+DOC", "+SEQ []", "=VAL :a", "-SEQ", "-DOC"],
    );
}

#[test]
fn anchor_and_alias_problems() {
    assert_recovers(
        "a: *x",
        &["undefined-alias"],
        &["+DOC", "+MAP", "=VAL :a", "=ALI *x", "-MAP", "-DOC"],
    );
    assert_codes(
        "a: &x 1\nb: &x 2\nc: *x",
        &["unused-anchor", "duplicate-anchor"],
    );
    assert_codes("a: &x 1", &["unused-anchor"]);
    assert_codes("a: &x 1\nb: !t *x", &["alias-with-properties"]);
    assert_codes("a: &x &y 1\nb: *x", &["duplicate-node-property"]);
    assert_codes("a: !t !u 1", &["duplicate-node-property"]);
    let (_, _, problems) = parse("a: &x 1\nb: &x 2\nc: *x");
    assert_eq!(
        problems[0].kind,
        YamlSyntaxProblemKind::UnusedAnchor {
            name: "x".to_owned()
        }
    );
    assert_eq!(
        problems[1].kind,
        YamlSyntaxProblemKind::DuplicateAnchor {
            name: "x".to_owned()
        }
    );
}

#[test]
fn directive_problems() {
    assert_recovers(
        "%YAML 1.2\n%YAML 1.1\n---\nfoo",
        &["unsupported-yaml-version", "duplicate-yaml-directive"],
        &["+DOC ---", "=VAL :foo", "-DOC"],
    );
    assert_recovers(
        "%YAML 2.0\n---\nfoo",
        &["unsupported-yaml-version"],
        &["+DOC ---", "=VAL :foo", "-DOC"],
    );
    assert_recovers(
        "%YAML 1.1\nfoo",
        &["directive-without-document-start"],
        &["+DOC", "=VAL :foo", "-DOC"],
    );
    assert_recovers(
        "!e!foo bar",
        &["undefined-tag-handle"],
        &["+DOC", "=VAL <!e!foo> :bar", "-DOC"],
    );
    assert_recovers(
        "%TAG ! !foo\n%TAG ! !foo\n---\nbar",
        &["duplicate-tag-directive"],
        &["+DOC ---", "=VAL :bar", "-DOC"],
    );
}

#[test]
fn problems_point_at_the_problem() {
    let (source, _, problems) = parse("a: [b\nc: *missing\n");
    let spans: Vec<_> = problems
        .iter()
        .map(|problem| slice(&source, problem.span))
        .collect();
    assert_eq!(spans, ["[", ":", "*missing"]);
}

#[test]
fn every_syntax_error_leaves_the_parse_complete() {
    for input in ["a: \"x", "[a", "a: *x", "a:\n\tb", "{a: b]"] {
        let (_, stream, diagnostics) = parse(input);
        assert!(!diagnostics.is_empty());
        assert_eq!(stream.documents.len(), 1);
    }
}

#[test]
fn a_doubled_single_quote_at_the_parent_indentation_ends_the_scalar() {
    assert_recovers(
        "a: 'x\n''\nb: 1\n",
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
