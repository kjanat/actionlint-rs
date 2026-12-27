use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::BlockScalarChompingIndicator;
use actionlint_yaml_syntax::BlockScalarHeader;
use actionlint_yaml_syntax::GithubYamlVerdict;
use actionlint_yaml_syntax::ScalarNode;
use actionlint_yaml_syntax::ScalarSourceSegmentOrigin;
use actionlint_yaml_syntax::ScalarStyle;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use indoc::indoc;

use crate::common::codes;
use crate::common::error_codes;
use crate::common::first_root;
use crate::common::parse;
use crate::common::slice;

const RUNNER_REFERENCE_CASES: [(&str, &str, &str); 18] = [
    (
        "plain",
        "run: echo ${{ github_repository }}\n",
        "echo ${{ github_repository }}",
    ),
    (
        "literal-eof",
        indoc! {r#"
            run: |
              echo ${{ github.ref
        "#},
        "echo ${{ github.ref\n",
    ),
    (
        "literal-strip-eof",
        indoc! {r#"
            run: |-
              echo ${{ github.ref
        "#},
        "echo ${{ github.ref",
    ),
    (
        "literal-keep-eof",
        indoc! {r#"
            run: |+
              echo ${{ github.ref

        "#},
        indoc! {r#"
            echo ${{ github.ref

        "#},
    ),
    (
        "folded-eof",
        indoc! {r#"
            run: >
              echo first
              ${{ github.ref
        "#},
        "echo first ${{ github.ref\n",
    ),
    (
        "double-escape",
        "run: \"echo ${{ \\u0067ithub_repository }}\"\n",
        "echo ${{ github_repository }}",
    ),
    (
        "single-escape",
        "run: 'echo ''hi'' ${{ github_repository }}'\n",
        "echo 'hi' ${{ github_repository }}",
    ),
    (
        "folded",
        indoc! {r#"
            run: >-
              echo first
              ${{ github_repository }}
        "#},
        "echo first ${{ github_repository }}",
    ),
    (
        "tag-double",
        "run: !!str \"echo ${{ github_repository }}\"\n",
        "echo ${{ github_repository }}",
    ),
    (
        "tag-single",
        "run: !!str 'echo ${{ github_repository }}'\n",
        "echo ${{ github_repository }}",
    ),
    (
        "tag-plain",
        "run: !!str echo ${{ github_repository }}\n",
        "echo ${{ github_repository }}",
    ),
    (
        "tag-literal",
        indoc! {r#"
            run: !!str |
              echo ${{ github_repository }}
        "#},
        "echo ${{ github_repository }}\n",
    ),
    (
        "tag-folded",
        indoc! {r#"
            run: !!str >
              echo ${{ github_repository }}
        "#},
        "echo ${{ github_repository }}\n",
    ),
    (
        "anchor-double",
        "run: &script \"echo ${{ github_repository }}\"\n",
        "echo ${{ github_repository }}",
    ),
    (
        "tag-anchor-double",
        "run: !!str &script \"echo ${{ github_repository }}\"\n",
        "echo ${{ github_repository }}",
    ),
    (
        "repeated",
        "run: echo ${{ github_repository }} ${{ github_repository }}\n",
        "echo ${{ github_repository }} ${{ github_repository }}",
    ),
    (
        "double-quoted-eof",
        indoc! {r#"
            run: "echo ${{ github.ref
              "
        "#},
        "echo ${{ github.ref ",
    ),
    (
        "single-quoted-eof",
        indoc! {r#"
            run: 'echo ${{ github.ref
              '
        "#},
        "echo ${{ github.ref ",
    ),
];

fn only_value(
    input: &str,
) -> (
    actionlint_diagnostics::source_text::SourceText,
    ScalarNode,
    Span,
) {
    let (source, stream, diagnostics) = parse(input);
    similar_asserts::assert_eq!(
        actual: error_codes(&diagnostics),
        expected: Vec::<String>::new(),
        "{input:?}"
    );
    let entry = &first_root(&stream).as_mapping().unwrap().entries[0];
    (
        source,
        entry.value.as_scalar().unwrap().clone(),
        entry.value.span,
    )
}

fn decoded_offset(scalar: &ScalarNode, needle: &str) -> usize {
    scalar.value.find(needle).unwrap()
}

fn source_offset(
    source: &actionlint_diagnostics::source_text::SourceText,
    needle: &str,
) -> ByteOffset {
    ByteOffset::from_usize(source.text().find(needle).unwrap()).unwrap()
}

#[test]
fn runner_reference_scalars_decode_and_start_where_the_runner_reports() {
    for (identifier, input, expected) in RUNNER_REFERENCE_CASES {
        let (source, scalar, node_span) = only_value(input);
        similar_asserts::assert_eq!(actual: scalar.value, expected: expected, "{identifier}");
        similar_asserts::assert_eq!(
            actual: &source.text()[..node_span.start().to_usize()],
            expected: "run: ",
            "{identifier}"
        );
        let expression = decoded_offset(&scalar, "${{");
        let mapped = scalar
            .source_map
            .source_offset_of_decoded_offset(expression)
            .unwrap();
        similar_asserts::assert_eq!(
            actual: mapped,
            expected: source_offset(&source, "${{"),
            "{identifier}"
        );
        let end = scalar
            .value
            .find("}}")
            .map_or(scalar.value.len(), |index| index + 2);
        let span = scalar
            .source_map
            .source_span_of_decoded_range(expression..end)
            .unwrap();
        similar_asserts::assert_eq!(
            actual: slice(&source, span).get(..3),
            expected: Some("${{"),
            "{identifier}"
        );
    }
}

#[test]
fn an_escape_maps_every_decoded_byte_to_the_whole_escape_sequence() {
    let (source, scalar, _) = only_value("run: \"echo ${{ \\u0067ithub_repository }}\"\n");
    let decoded_g = decoded_offset(&scalar, "github");
    let escape = source_offset(&source, "\\u0067");
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_offset_of_decoded_offset(decoded_g),
        expected: Some(escape)
    );
    let span = scalar
        .source_map
        .source_span_of_decoded_range(decoded_g..decoded_g + 1)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, span), expected: "\\u0067");
    let word = scalar
        .source_map
        .source_span_of_decoded_range(decoded_g..decoded_g + 6)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, word), expected: "\\u0067ithub");
    let segment = scalar
        .source_map
        .segments()
        .iter()
        .find(|segment| segment.origin() == ScalarSourceSegmentOrigin::EscapeSequence)
        .unwrap();
    similar_asserts::assert_eq!(actual: segment.decoded_range(), expected: decoded_g..decoded_g + 1);
}

#[test]
fn multi_byte_escapes_cover_every_decoded_byte() {
    let (source, scalar, _) = only_value("k: \"a\\u263Ab\\U0001F600c\"");
    similar_asserts::assert_eq!(actual: scalar.value, expected: "a\u{263A}b\u{1F600}c");
    for decoded in 1..4 {
        let span = scalar
            .source_map
            .source_span_of_decoded_range(decoded..decoded + 1)
            .unwrap();
        similar_asserts::assert_eq!(actual: slice(&source, span), expected: "\\u263A");
    }
    let emoji = decoded_offset(&scalar, "\u{1F600}");
    let span = scalar
        .source_map
        .source_span_of_decoded_range(emoji..emoji + 4)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, span), expected: "\\U0001F600");
    let c = decoded_offset(&scalar, "c");
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_offset_of_decoded_offset(c),
        expected: Some(source_offset(&source, "c\""))
    );
}

#[test]
fn a_doubled_single_quote_maps_to_both_quotes() {
    let (source, scalar, _) = only_value("k: 'it''s'");
    similar_asserts::assert_eq!(actual: scalar.value, expected: "it's");
    let span = scalar
        .source_map
        .source_span_of_decoded_range(2..3)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, span), expected: "''");
    similar_asserts::assert_eq!(actual: scalar.style, expected: ScalarStyle::SingleQuoted);
}

#[test]
fn folded_line_breaks_map_to_the_separation_they_replace() {
    let (source, scalar, _) = only_value(concat!("k: a  \n", "   b\n", "\n", "   c",));
    similar_asserts::assert_eq!(
        actual: scalar.value,
        expected: indoc! {r#"
        a b
        c"#}
    );
    let space = scalar
        .source_map
        .source_span_of_decoded_range(1..2)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, space), expected: concat!("  \n", "   ",));
    let line_feed = scalar
        .source_map
        .source_span_of_decoded_range(3..4)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, line_feed), expected: concat!("\n", "\n", "   ",));
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_offset_of_decoded_offset(1),
        expected: Some(source_offset(&source, "  \n"))
    );
    similar_asserts::assert_eq!(
        actual: scalar.source_map.segments()[1].origin(),
        expected: ScalarSourceSegmentOrigin::LineBreaks
    );
    let whole = scalar
        .source_map
        .source_span_of_decoded_range(0..scalar.value.len())
        .unwrap();
    similar_asserts::assert_eq!(actual: whole, expected: scalar.content_span);
}

#[test]
fn carriage_return_line_feed_folds_like_a_line_feed() {
    let (source, scalar, _) = only_value(concat!("k: \"a\r\n", "  b\"\r\n",));
    similar_asserts::assert_eq!(actual: scalar.value, expected: "a b");
    let space = scalar
        .source_map
        .source_span_of_decoded_range(1..2)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, space), expected: concat!("\r\n", "  ",));
    let (source, scalar, _) = only_value(concat!("k: |\r\n", "  a\r\n", "  b\r\n",));
    similar_asserts::assert_eq!(
        actual: scalar.value,
        expected: indoc! {r#"
        a
        b
    "#}
    );
    let first_break = scalar
        .source_map
        .source_span_of_decoded_range(1..2)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, first_break), expected: concat!("\r\n", "  ",));
    let final_break = scalar
        .source_map
        .source_span_of_decoded_range(3..4)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, final_break), expected: "\r\n");
    let (_, scalar, _) = only_value("k: 'a\r  b'");
    similar_asserts::assert_eq!(actual: scalar.value, expected: "a b");
}

#[test]
fn an_escaped_line_break_contributes_nothing() {
    let (source, scalar, _) = only_value(indoc! {r#"
        k: "ab \
           cd""#});
    similar_asserts::assert_eq!(actual: scalar.value, expected: "ab cd");
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_offset_of_decoded_offset(3),
        expected: Some(source_offset(&source, "cd"))
    );
    let (source, scalar, _) = only_value(indoc! {r#"
        k: "ab\


          cd""#});
    similar_asserts::assert_eq!(
        actual: scalar.value,
        expected: indoc! {r#"
        ab

        cd"#}
    );
    let breaks = scalar
        .source_map
        .source_span_of_decoded_range(2..4)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, breaks), expected: concat!("\\\n", "\n", "\n", "  ",));
}

#[test]
fn literal_block_scalars_skip_indentation_and_map_each_line() {
    let (source, scalar, node_span) = only_value(indoc! {r#"
        k: |
          x ${{ y }}
            z
    "#});
    similar_asserts::assert_eq!(
        actual: scalar.value,
        expected: indoc! {r#"
        x ${{ y }}
          z
    "#}
    );
    let expression = decoded_offset(&scalar, "${{");
    let span = scalar
        .source_map
        .source_span_of_decoded_range(expression..expression + 10)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, span), expected: concat!("${{ y }}\n", "   ",));
    let expression_only = scalar
        .source_map
        .source_span_of_decoded_range(expression..expression + 8)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, expression_only), expected: "${{ y }}");
    let z = decoded_offset(&scalar, "z");
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_offset_of_decoded_offset(z),
        expected: Some(source_offset(&source, "z"))
    );
    let line_break = scalar
        .source_map
        .source_span_of_decoded_range(10..11)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, line_break), expected: concat!("\n", "  ",));
    let final_break = scalar
        .source_map
        .source_span_of_decoded_range(14..15)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, final_break), expected: "\n");
    similar_asserts::assert_eq!(
        actual: slice(&source, scalar.content_span),
        expected: indoc! {r#"
            |
              x ${{ y }}
                z"#}
    );
    similar_asserts::assert_eq!(actual: node_span, expected: scalar.content_span);
    similar_asserts::assert_eq!(
        actual: scalar.style,
        expected: ScalarStyle::Literal(BlockScalarHeader {
            chomping: BlockScalarChompingIndicator::Clip,
            explicit_indentation_indicator: None
        })
    );
}

#[test]
fn block_scalar_chomping_decides_which_trailing_breaks_have_sources() {
    let (source, keep, _) = only_value(indoc! {r#"
        k: |+
          a


        next: 1
    "#});
    similar_asserts::assert_eq!(
        actual: keep.value,
        expected: indoc! {r#"
        a


    "#}
    );
    let trailing = keep.source_map.source_span_of_decoded_range(1..4).unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, trailing), expected: concat!("\n", "\n", "\n",));
    let (_, strip, _) = only_value(indoc! {r#"
        k: |-
          a

    "#});
    similar_asserts::assert_eq!(actual: strip.value, expected: "a");
    similar_asserts::assert_eq!(actual: strip.source_map.segments().len(), expected: 1);
    let (_, clip_at_end, _) = only_value(indoc! {r#"
        k: >
          a
          b"#});
    similar_asserts::assert_eq!(actual: clip_at_end.value, expected: "a b");
    let (source, leading, _) = only_value(indoc! {r#"
        k: |


          a
    "#});
    similar_asserts::assert_eq!(
        actual: leading.value,
        expected: indoc! {r#"


        a
    "#}
    );
    let leading_breaks = leading
        .source_map
        .source_span_of_decoded_range(0..2)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, leading_breaks), expected: concat!("\n", "\n", "  ",));
    let (_, keep_without_content, _) = only_value(indoc! {r#"
        k: |+


    "#});
    similar_asserts::assert_eq!(actual: keep_without_content.value, expected: concat!("\n", "\n",));
    let (_, keep_at_end, _) = only_value(indoc! {r#"
        k: |+
          a"#});
    similar_asserts::assert_eq!(actual: keep_at_end.value, expected: "a");
    let (_, clip_without_content, _) = only_value(indoc! {r#"
        k: |

    "#});
    similar_asserts::assert_eq!(actual: clip_without_content.value, expected: "");
}

#[test]
fn folded_block_scalars_map_folds_and_preserved_breaks() {
    let (source, scalar, _) = only_value(indoc! {r#"
        k: >
          a
          b

          c
           d
    "#});
    similar_asserts::assert_eq!(
        actual: scalar.value,
        expected: indoc! {r#"
        a b
        c
         d
    "#}
    );
    let fold = scalar
        .source_map
        .source_span_of_decoded_range(1..2)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, fold), expected: concat!("\n", "  ",));
    let blank_line = scalar
        .source_map
        .source_span_of_decoded_range(3..4)
        .unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, blank_line), expected: concat!("\n", "\n", "  ",));
}

#[test]
fn explicit_indentation_keeps_extra_spaces_as_content() {
    let (source, scalar, _) = only_value(indoc! {r#"
        k: |2
            indented
    "#});
    similar_asserts::assert_eq!(actual: scalar.value, expected: "  indented\n");
    similar_asserts::assert_eq!(
        actual: scalar.style,
        expected: ScalarStyle::Literal(BlockScalarHeader {
            chomping: BlockScalarChompingIndicator::Clip,
            explicit_indentation_indicator: Some(2)
        })
    );
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_offset_of_decoded_offset(0),
        expected: Some(source_offset(&source, "  indented"))
    );
    let (_, top_level, _) = {
        let (source, stream, diagnostics) = parse(indoc! {r#"
            --- |1
              two
        "#});
        similar_asserts::assert_eq!(
            actual: codes(&diagnostics),
            expected: Vec::<String>::new()
        );
        let scalar = first_root(&stream).as_scalar().unwrap().clone();
        (source, scalar, ())
    };
    similar_asserts::assert_eq!(actual: top_level.value, expected: " two\n");
}

#[test]
fn a_value_copied_from_one_source_range_has_a_verbatim_source_span() {
    for (text, verbatim) in [
        ("k: &a !!str owner/repo@v1\n", Some("owner/repo@v1")),
        ("k: 'owner/repo@v1'\n", Some("owner/repo@v1")),
        ("k: \"owner/repo@v1\"\n", Some("owner/repo@v1")),
        (
            indoc! {r#"
            k: >-
              owner/repo@v1
        "#},
            Some("owner/repo@v1"),
        ),
        ("k: ''\n", Some("")),
        ("k: \"owner\\x2Frepo@v1\"\n", None),
        ("k: 'it''s'\n", None),
        (
            indoc! {r#"
            k: a
              b
        "#},
            None,
        ),
        (
            indoc! {r#"
            k: |
              owner/repo@v1
        "#},
            None,
        ),
    ] {
        let (source, scalar, _) = only_value(text);
        let span = scalar.source_map.verbatim_source_span();
        similar_asserts::assert_eq!(actual: span.map(|span| slice(&source, span)), expected: verbatim, "{text}");
        if let Some(span) = span {
            similar_asserts::assert_eq!(actual: slice(&source, span), expected: scalar.value, "{text}");
        }
    }
    let (source, scalar, _) = only_value("k: ''\n");
    similar_asserts::assert_eq!(
        actual: scalar.source_map.verbatim_source_span().map(Span::start),
        expected: Some(source_offset(&source, "'\n"))
    );
}

#[test]
fn offsets_outside_the_value_have_no_source() {
    let (source, scalar, _) = only_value("k: abc");
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_offset_of_decoded_offset(4),
        expected: None
    );
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_span_of_decoded_range(1..4),
        expected: None
    );
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_span_of_decoded_range(5..6),
        expected: None
    );
    let reversed = std::ops::Range { start: 2, end: 1 };
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_span_of_decoded_range(reversed),
        expected: None
    );
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_span_of_decoded_range(1..1),
        expected: Some(Span::empty_at(source_offset(&source, "bc")))
    );
    similar_asserts::assert_eq!(
        actual: scalar.source_map.source_offset_of_decoded_offset(3),
        expected: Some(source.end_offset())
    );
}

#[test]
fn an_empty_value_maps_its_only_offset_to_where_it_would_start() {
    let (source, stream, _) = parse(indoc! {r#"
        k:
        other: ''
    "#});
    let mapping = first_root(&stream).as_mapping().unwrap();
    let empty = mapping.entries[0].value.as_scalar().unwrap();
    similar_asserts::assert_eq!(
        actual: empty.source_map.source_offset_of_decoded_offset(0),
        expected: Some(source_offset(
            &source,
            indoc! {r#"

            other"#}
        ))
    );
    let quoted = mapping.entries[1].value.as_scalar().unwrap();
    similar_asserts::assert_eq!(
        actual: quoted.source_map.source_offset_of_decoded_offset(0),
        expected: Some(source_offset(&source, "'\n"))
    );
}

#[test]
fn an_invalid_escape_is_kept_as_copied_source_text() {
    let source = crate::common::source("k: \"a\\qb\\x4\"");
    let stream = actionlint_yaml_syntax::parse_yaml(&source);
    let scalar = first_root(&stream).as_mapping().unwrap().entries[0]
        .value
        .as_scalar()
        .unwrap()
        .clone();
    similar_asserts::assert_eq!(actual: scalar.value, expected: "a\\qb\\x4");
    crate::common::assert_source_map_invariants(&source, &scalar);
    let problems = crate::common::reported_problems(&stream);
    similar_asserts::assert_eq!(
        actual: crate::common::codes(&problems),
        expected: ["invalid-escape", "invalid-escape"]
    );
    similar_asserts::assert_eq!(actual: slice(&source, problems[0].span), expected: "\\q");
    similar_asserts::assert_eq!(actual: slice(&source, problems[1].span), expected: "\\x4");
    similar_asserts::assert_eq!(
        actual: problems[0].kind,
        expected: YamlSyntaxProblemKind::InvalidEscape {
            sequence: "\\q".to_owned()
        }
    );
}

#[test]
fn unicode_escape_bounds_follow_the_go_decoder() {
    for (escape, expected) in [
        ("\\x00", Some("\0")),
        ("\\xFF", Some("\u{FF}")),
        ("\\uD7FF", Some("\u{D7FF}")),
        ("\\uD800", None),
        ("\\uDFFF", None),
        ("\\uE000", Some("\u{E000}")),
        ("\\U0001F600", Some("\u{1F600}")),
        ("\\U0010FFFF", Some("\u{10FFFF}")),
        ("\\U00110000", None),
        ("\\U7FFFFFFF", None),
        ("\\UFFFFFFFF", None),
    ] {
        let source = crate::common::source(&format!("\"{escape}\""));
        let stream = actionlint_yaml_syntax::parse_yaml(&source);
        let value = &first_root(&stream).as_scalar().unwrap().value;
        match expected {
            Some(expected) => {
                similar_asserts::assert_eq!(actual: value, expected: expected, "{escape}");
                similar_asserts::assert_eq!(
                    actual: codes(&crate::common::reported_problems(&stream)),
                    expected: Vec::<String>::new(),
                    "{escape}"
                );
            }
            None => {
                similar_asserts::assert_eq!(actual: value, expected: escape, "{escape}");
                similar_asserts::assert_eq!(
                    actual: codes(&crate::common::reported_problems(&stream)),
                    expected: ["invalid-escape"],
                    "{escape}"
                );
            }
        }
    }
}

#[test]
fn every_simple_escape_decodes() {
    let (_, stream, diagnostics) = parse(r#""\0\a\b\t\	\n\v\f\r\e\ \"\\\N\_\L\P""#);
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: Vec::<String>::new());
    similar_asserts::assert_eq!(
        actual: first_root(&stream).as_scalar().unwrap().value,
        expected: concat!(
            "\0\u{7}\u{8}\t\t\n",
            "\u{b}\u{c}\r\u{1b} \"\\\u{85}\u{a0}\u{2028}\u{2029}",
        )
    );
}

#[test]
fn github_decodes_an_escaped_single_quote_and_rejects_an_escaped_slash() {
    let (source, stream, diagnostics) = parse(r#""it\'s""#);
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: Vec::<String>::new());
    similar_asserts::assert_eq!(
        actual: first_root(&stream).as_scalar().unwrap().value,
        expected: "it's"
    );
    let problems: Vec<_> = stream
        .syntax_problems
        .iter()
        .map(|problem| {
            (
                problem.kind.clone(),
                slice(&source, problem.span),
                problem.github_verdict(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: problems,
        expected: [(
            YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar,
            "\\'",
            GithubYamlVerdict::AcceptsAgainstTheYamlSpecification
        )]
    );
    let (_, _, diagnostics) = parse(r#""a\/b""#);
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: ["invalid-escape"]);
}

#[test]
fn a_backslash_at_the_end_of_input_is_an_invalid_escape() {
    let source = crate::common::source("\"a\\");
    let stream = actionlint_yaml_syntax::parse_yaml(&source);
    similar_asserts::assert_eq!(
        actual: crate::common::codes(&crate::common::reported_problems(&stream)),
        expected: ["unterminated-quoted-scalar", "invalid-escape"]
    );
    similar_asserts::assert_eq!(actual: first_root(&stream).as_scalar().unwrap().value, expected: "a\\");
}

#[test]
fn a_decoded_range_in_a_text_of_many_lines_gives_only_the_segments_that_hold_it() {
    let decoded_text_of_segments = |line_count: usize, decoded: std::ops::Range<usize>| {
        let lines: String = (0..line_count).map(|_| "  abc\n").collect();
        let (_, scalar, _) = only_value(&format!("run: |\n{lines}"));
        scalar
            .source_map
            .segments_in_decoded_range(decoded)
            .iter()
            .map(|segment| scalar.value[segment.decoded_range()].to_owned())
            .collect::<Vec<String>>()
    };
    for line_count in [10, 1000] {
        let last_line = (line_count - 1) * "abc\n".len();
        similar_asserts::assert_eq!(
            actual: [
                last_line + 1..last_line + 2,
                last_line - 2..last_line + 1,
                last_line..last_line,
                0..0,
            ]
            .map(|decoded| decoded_text_of_segments(line_count, decoded)),
            expected: [vec!["abc"], vec!["abc", "\n", "abc"], vec![], vec![]]
        );
    }
}
