use actionlint_source_text::{ByteOffset, ColumnUnit, LineColumn, Span};
use actionlint_yaml_syntax::{
    BlockScalarChompingIndicator, BlockScalarHeader, GithubYamlVerdict, ScalarNode,
    ScalarSourceSegmentOrigin, ScalarStyle, YamlSyntaxProblem, YamlSyntaxProblemKind,
};
use indoc::indoc;

use crate::common::{error_codes, first_root, parse, slice};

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

fn only_value(input: &str) -> (actionlint_source_text::SourceText, ScalarNode, Span) {
    let (source, stream, diagnostics) = parse(input);
    assert!(
        error_codes(&diagnostics).is_empty(),
        "{input:?}: {diagnostics:?}"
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

fn source_offset(source: &actionlint_source_text::SourceText, needle: &str) -> ByteOffset {
    ByteOffset::from_usize(source.text().find(needle).unwrap()).unwrap()
}

#[test]
fn runner_reference_scalars_decode_and_start_where_the_runner_reports() {
    for (identifier, input, expected) in RUNNER_REFERENCE_CASES {
        let (source, scalar, node_span) = only_value(input);
        assert_eq!(scalar.value, expected, "{identifier}");
        assert_eq!(
            source.line_column(node_span.start(), ColumnUnit::UnicodeScalarValues),
            Some(LineColumn {
                one_based_line: 1,
                one_based_column: 6
            }),
            "{identifier}"
        );
        let expression = decoded_offset(&scalar, "${{");
        let mapped = scalar
            .source_map
            .source_offset_of_decoded_offset(expression)
            .unwrap();
        assert_eq!(mapped, source_offset(&source, "${{"), "{identifier}");
        let end = scalar
            .value
            .find("}}")
            .map_or(scalar.value.len(), |index| index + 2);
        let span = scalar
            .source_map
            .source_span_of_decoded_range(expression..end)
            .unwrap();
        assert!(slice(&source, span).starts_with("${{"), "{identifier}");
    }
}

#[test]
fn an_escape_maps_every_decoded_byte_to_the_whole_escape_sequence() {
    let (source, scalar, _) = only_value("run: \"echo ${{ \\u0067ithub_repository }}\"\n");
    let decoded_g = decoded_offset(&scalar, "github");
    let escape = source_offset(&source, "\\u0067");
    assert_eq!(
        scalar.source_map.source_offset_of_decoded_offset(decoded_g),
        Some(escape)
    );
    let span = scalar
        .source_map
        .source_span_of_decoded_range(decoded_g..decoded_g + 1)
        .unwrap();
    assert_eq!(slice(&source, span), "\\u0067");
    let word = scalar
        .source_map
        .source_span_of_decoded_range(decoded_g..decoded_g + 6)
        .unwrap();
    assert_eq!(slice(&source, word), "\\u0067ithub");
    let segment = scalar
        .source_map
        .segments()
        .iter()
        .find(|segment| segment.origin() == ScalarSourceSegmentOrigin::EscapeSequence)
        .unwrap();
    assert_eq!(segment.decoded_range(), decoded_g..decoded_g + 1);
}

#[test]
fn multi_byte_escapes_cover_every_decoded_byte() {
    let (source, scalar, _) = only_value("k: \"a\\u263Ab\\U0001F600c\"");
    assert_eq!(scalar.value, "a\u{263A}b\u{1F600}c");
    for decoded in 1..4 {
        let span = scalar
            .source_map
            .source_span_of_decoded_range(decoded..decoded + 1)
            .unwrap();
        assert_eq!(slice(&source, span), "\\u263A");
    }
    let emoji = decoded_offset(&scalar, "\u{1F600}");
    let span = scalar
        .source_map
        .source_span_of_decoded_range(emoji..emoji + 4)
        .unwrap();
    assert_eq!(slice(&source, span), "\\U0001F600");
    let c = decoded_offset(&scalar, "c");
    assert_eq!(
        scalar.source_map.source_offset_of_decoded_offset(c),
        Some(source_offset(&source, "c\""))
    );
}

#[test]
fn a_doubled_single_quote_maps_to_both_quotes() {
    let (source, scalar, _) = only_value("k: 'it''s'");
    assert_eq!(scalar.value, "it's");
    let span = scalar
        .source_map
        .source_span_of_decoded_range(2..3)
        .unwrap();
    assert_eq!(slice(&source, span), "''");
    assert_eq!(scalar.style, ScalarStyle::SingleQuoted);
}

#[test]
fn folded_line_breaks_map_to_the_separation_they_replace() {
    let (source, scalar, _) = only_value(concat!("k: a  \n", "   b\n", "\n", "   c",));
    assert_eq!(
        scalar.value,
        indoc! {r#"
        a b
        c"#}
    );
    let space = scalar
        .source_map
        .source_span_of_decoded_range(1..2)
        .unwrap();
    assert_eq!(slice(&source, space), concat!("  \n", "   ",));
    let line_feed = scalar
        .source_map
        .source_span_of_decoded_range(3..4)
        .unwrap();
    assert_eq!(slice(&source, line_feed), concat!("\n", "\n", "   ",));
    assert_eq!(
        scalar.source_map.source_offset_of_decoded_offset(1),
        Some(source_offset(&source, "  \n"))
    );
    assert_eq!(
        scalar.source_map.segments()[1].origin(),
        ScalarSourceSegmentOrigin::LineBreaks
    );
    let whole = scalar
        .source_map
        .source_span_of_decoded_range(0..scalar.value.len())
        .unwrap();
    assert_eq!(whole, scalar.content_span);
}

#[test]
fn carriage_return_line_feed_folds_like_a_line_feed() {
    let (source, scalar, _) = only_value(concat!("k: \"a\r\n", "  b\"\r\n",));
    assert_eq!(scalar.value, "a b");
    let space = scalar
        .source_map
        .source_span_of_decoded_range(1..2)
        .unwrap();
    assert_eq!(slice(&source, space), concat!("\r\n", "  ",));
    let (source, scalar, _) = only_value(concat!("k: |\r\n", "  a\r\n", "  b\r\n",));
    assert_eq!(
        scalar.value,
        indoc! {r#"
        a
        b
    "#}
    );
    let first_break = scalar
        .source_map
        .source_span_of_decoded_range(1..2)
        .unwrap();
    assert_eq!(slice(&source, first_break), concat!("\r\n", "  ",));
    let final_break = scalar
        .source_map
        .source_span_of_decoded_range(3..4)
        .unwrap();
    assert_eq!(slice(&source, final_break), "\r\n");
    let (_, scalar, _) = only_value("k: 'a\r  b'");
    assert_eq!(scalar.value, "a b");
}

#[test]
fn an_escaped_line_break_contributes_nothing() {
    let (source, scalar, _) = only_value(indoc! {r#"
        k: "ab \
           cd""#});
    assert_eq!(scalar.value, "ab cd");
    assert_eq!(
        scalar.source_map.source_offset_of_decoded_offset(3),
        Some(source_offset(&source, "cd"))
    );
    let (source, scalar, _) = only_value(indoc! {r#"
        k: "ab\


          cd""#});
    assert_eq!(
        scalar.value,
        indoc! {r#"
        ab

        cd"#}
    );
    let breaks = scalar
        .source_map
        .source_span_of_decoded_range(2..4)
        .unwrap();
    assert_eq!(slice(&source, breaks), concat!("\\\n", "\n", "\n", "  ",));
}

#[test]
fn literal_block_scalars_skip_indentation_and_map_each_line() {
    let (source, scalar, node_span) = only_value(indoc! {r#"
        k: |
          x ${{ y }}
            z
    "#});
    assert_eq!(
        scalar.value,
        indoc! {r#"
        x ${{ y }}
          z
    "#}
    );
    let expression = decoded_offset(&scalar, "${{");
    let span = scalar
        .source_map
        .source_span_of_decoded_range(expression..expression + 10)
        .unwrap();
    assert_eq!(slice(&source, span), concat!("${{ y }}\n", "   ",));
    let expression_only = scalar
        .source_map
        .source_span_of_decoded_range(expression..expression + 8)
        .unwrap();
    assert_eq!(slice(&source, expression_only), "${{ y }}");
    let z = decoded_offset(&scalar, "z");
    assert_eq!(
        scalar.source_map.source_offset_of_decoded_offset(z),
        Some(source_offset(&source, "z"))
    );
    let line_break = scalar
        .source_map
        .source_span_of_decoded_range(10..11)
        .unwrap();
    assert_eq!(slice(&source, line_break), concat!("\n", "  ",));
    let final_break = scalar
        .source_map
        .source_span_of_decoded_range(14..15)
        .unwrap();
    assert_eq!(slice(&source, final_break), "\n");
    assert_eq!(
        slice(&source, scalar.content_span),
        indoc! {r#"
            |
              x ${{ y }}
                z"#}
    );
    assert_eq!(node_span, scalar.content_span);
    assert_eq!(
        scalar.style,
        ScalarStyle::Literal(BlockScalarHeader {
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
    assert_eq!(
        keep.value,
        indoc! {r#"
        a


    "#}
    );
    let trailing = keep.source_map.source_span_of_decoded_range(1..4).unwrap();
    assert_eq!(slice(&source, trailing), concat!("\n", "\n", "\n",));
    let (_, strip, _) = only_value(indoc! {r#"
        k: |-
          a

    "#});
    assert_eq!(strip.value, "a");
    assert_eq!(strip.source_map.segments().len(), 1);
    let (_, clip_at_end, _) = only_value(indoc! {r#"
        k: >
          a
          b"#});
    assert_eq!(clip_at_end.value, "a b");
    let (source, leading, _) = only_value(indoc! {r#"
        k: |


          a
    "#});
    assert_eq!(
        leading.value,
        indoc! {r#"


        a
    "#}
    );
    let leading_breaks = leading
        .source_map
        .source_span_of_decoded_range(0..2)
        .unwrap();
    assert_eq!(slice(&source, leading_breaks), concat!("\n", "\n", "  ",));
    let (_, keep_without_content, _) = only_value(indoc! {r#"
        k: |+


    "#});
    assert_eq!(keep_without_content.value, concat!("\n", "\n",));
    let (_, keep_at_end, _) = only_value(indoc! {r#"
        k: |+
          a"#});
    assert_eq!(keep_at_end.value, "a");
    let (_, clip_without_content, _) = only_value(indoc! {r#"
        k: |

    "#});
    assert_eq!(clip_without_content.value, "");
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
    assert_eq!(
        scalar.value,
        indoc! {r#"
        a b
        c
         d
    "#}
    );
    let fold = scalar
        .source_map
        .source_span_of_decoded_range(1..2)
        .unwrap();
    assert_eq!(slice(&source, fold), concat!("\n", "  ",));
    let blank_line = scalar
        .source_map
        .source_span_of_decoded_range(3..4)
        .unwrap();
    assert_eq!(slice(&source, blank_line), concat!("\n", "\n", "  ",));
}

#[test]
fn explicit_indentation_keeps_extra_spaces_as_content() {
    let (source, scalar, _) = only_value(indoc! {r#"
        k: |2
            indented
    "#});
    assert_eq!(scalar.value, "  indented\n");
    assert_eq!(
        scalar.style,
        ScalarStyle::Literal(BlockScalarHeader {
            chomping: BlockScalarChompingIndicator::Clip,
            explicit_indentation_indicator: Some(2)
        })
    );
    assert_eq!(
        scalar.source_map.source_offset_of_decoded_offset(0),
        Some(source_offset(&source, "  indented"))
    );
    let (_, top_level, _) = {
        let (source, stream, diagnostics) = parse(indoc! {r#"
            --- |1
              two
        "#});
        assert!(diagnostics.is_empty());
        let scalar = first_root(&stream).as_scalar().unwrap().clone();
        (source, scalar, ())
    };
    assert_eq!(top_level.value, " two\n");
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
        assert_eq!(span.map(|span| slice(&source, span)), verbatim, "{text}");
        if let Some(span) = span {
            assert_eq!(slice(&source, span), scalar.value, "{text}");
        }
    }
    let (source, scalar, _) = only_value("k: ''\n");
    assert_eq!(
        scalar.source_map.verbatim_source_span().map(Span::start),
        Some(source_offset(&source, "'\n"))
    );
}

#[test]
fn offsets_outside_the_value_have_no_source() {
    let (source, scalar, _) = only_value("k: abc");
    assert_eq!(scalar.source_map.source_offset_of_decoded_offset(4), None);
    assert_eq!(scalar.source_map.source_span_of_decoded_range(1..4), None);
    assert_eq!(scalar.source_map.source_span_of_decoded_range(5..6), None);
    let reversed = std::ops::Range { start: 2, end: 1 };
    assert_eq!(
        scalar.source_map.source_span_of_decoded_range(reversed),
        None
    );
    let empty = scalar
        .source_map
        .source_span_of_decoded_range(1..1)
        .unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.start(), source_offset(&source, "bc"));
    assert_eq!(
        scalar.source_map.source_offset_of_decoded_offset(3),
        Some(source.end_offset())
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
    assert!(empty.is_empty_node());
    assert_eq!(
        empty.source_map.source_offset_of_decoded_offset(0),
        Some(source_offset(
            &source,
            indoc! {r#"

            other"#}
        ))
    );
    let quoted = mapping.entries[1].value.as_scalar().unwrap();
    assert!(!quoted.is_empty_node());
    assert_eq!(
        quoted.source_map.source_offset_of_decoded_offset(0),
        Some(source_offset(&source, "'\n"))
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
    assert_eq!(scalar.value, "a\\qb\\x4");
    crate::common::assert_source_map_invariants(&source, &scalar);
    let problems = crate::common::reported_problems(&stream);
    assert_eq!(
        crate::common::codes(&problems),
        ["invalid-escape", "invalid-escape"]
    );
    assert_eq!(slice(&source, problems[0].span), "\\q");
    assert_eq!(slice(&source, problems[1].span), "\\x4");
    assert_eq!(
        problems[0].kind,
        YamlSyntaxProblemKind::InvalidEscape {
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
                assert_eq!(value, expected, "{escape}");
                assert!(
                    crate::common::reported_problems(&stream).is_empty(),
                    "{escape}"
                );
            }
            None => {
                assert_eq!(value, escape, "{escape}");
                assert_eq!(
                    crate::common::codes(&crate::common::reported_problems(&stream)),
                    ["invalid-escape"],
                    "{escape}"
                );
            }
        }
    }
}

#[test]
fn every_simple_escape_decodes() {
    let (_, stream, diagnostics) = parse(r#""\0\a\b\t\	\n\v\f\r\e\ \"\\\N\_\L\P""#);
    assert!(diagnostics.is_empty());
    assert_eq!(
        first_root(&stream).as_scalar().unwrap().value,
        concat!(
            "\0\u{7}\u{8}\t\t\n",
            "\u{b}\u{c}\r\u{1b} \"\\\u{85}\u{a0}\u{2028}\u{2029}",
        )
    );
}

#[test]
fn github_decodes_an_escaped_single_quote_and_rejects_an_escaped_slash() {
    let (_, stream, diagnostics) = parse(r#""it\'s""#);
    assert!(diagnostics.is_empty());
    assert_eq!(first_root(&stream).as_scalar().unwrap().value, "it's");
    assert_eq!(
        stream.syntax_problems,
        [YamlSyntaxProblem {
            span: Span::new(ByteOffset::new(3), ByteOffset::new(5)).unwrap(),
            kind: YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar,
        }]
    );
    assert_eq!(
        stream.syntax_problems[0].github_verdict(),
        GithubYamlVerdict::AcceptsAgainstTheYamlSpecification
    );
    let (_, _, diagnostics) = parse(r#""a\/b""#);
    assert_eq!(crate::common::codes(&diagnostics), ["invalid-escape"]);
}

#[test]
fn a_backslash_at_the_end_of_input_is_an_invalid_escape() {
    let source = crate::common::source("\"a\\");
    let stream = actionlint_yaml_syntax::parse_yaml(&source);
    assert_eq!(
        crate::common::codes(&crate::common::reported_problems(&stream)),
        ["unterminated-quoted-scalar", "invalid-escape"]
    );
    assert_eq!(first_root(&stream).as_scalar().unwrap().value, "a\\");
}
