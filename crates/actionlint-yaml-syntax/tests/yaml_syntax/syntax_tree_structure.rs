use actionlint_source_text::Span;
use actionlint_yaml_syntax::{
    CollectionStyle, CommentPlacement, DirectiveKind, ScalarStyle, TagNotation,
};
use indoc::indoc;

use crate::common::{codes, events, first_root, mapping_value, parse, slice};

#[test]
fn keys_values_and_indicators_have_spans() {
    let (source, stream, diagnostics) = parse(indoc! {r#"
        ? explicit
        : 1
        implicit: 2
    "#});
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: Vec::<String>::new());
    let mapping = first_root(&stream).as_mapping().unwrap();
    similar_asserts::assert_eq!(actual: mapping.style, expected: CollectionStyle::Block);
    let explicit = &mapping.entries[0];
    similar_asserts::assert_eq!(
        actual: slice(&source, explicit.explicit_key_indicator.unwrap()),
        expected: "?"
    );
    similar_asserts::assert_eq!(actual: slice(&source, explicit.key.span), expected: "explicit");
    similar_asserts::assert_eq!(
        actual: slice(&source, explicit.value_indicator.unwrap()),
        expected: ":"
    );
    similar_asserts::assert_eq!(actual: slice(&source, explicit.value.span), expected: "1");
    let implicit = &mapping.entries[1];
    similar_asserts::assert_eq!(actual: implicit.explicit_key_indicator, expected: None);
    similar_asserts::assert_eq!(actual: slice(&source, implicit.key.span), expected: "implicit");
    similar_asserts::assert_eq!(actual: slice(&source, implicit.value.span), expected: "2");
    similar_asserts::assert_eq!(
        actual: slice(&source, first_root(&stream).span),
        expected: indoc! {r#"
            ? explicit
            : 1
            implicit: 2"#}
    );
}

#[test]
fn a_key_without_a_value_gets_an_empty_value_after_the_key() {
    let (source, stream, _) = parse("{a, b: }");
    let mapping = first_root(&stream).as_mapping().unwrap();
    let without_indicator = &mapping.entries[0];
    similar_asserts::assert_eq!(actual: without_indicator.value_indicator, expected: None);
    similar_asserts::assert_eq!(
        actual: without_indicator.value.span,
        expected: Span::empty_at(without_indicator.key.span.end())
    );
    similar_asserts::assert_eq!(
        actual: slice(&source, first_root(&stream).span),
        expected: "{a, b: }"
    );
}

#[test]
fn properties_have_spans_and_the_node_span_starts_at_the_first_property() {
    let (source, stream, _) = parse(indoc! {r#"
        k: !!str &a v
        other: *a
    "#});
    let value = mapping_value(first_root(&stream), "k");
    similar_asserts::assert_eq!(actual: slice(&source, value.span), expected: "!!str &a v");
    let tag = value.properties.tag.as_ref().unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, tag.span), expected: "!!str");
    similar_asserts::assert_eq!(
        actual: tag.notation,
        expected: TagNotation::Shorthand {
            handle: "!!".to_owned(),
            suffix: "str".to_owned()
        }
    );
    similar_asserts::assert_eq!(actual: tag.resolved.as_deref(), expected: Some("tag:yaml.org,2002:str"));
    let anchor = value.properties.anchor.as_ref().unwrap();
    similar_asserts::assert_eq!(actual: anchor.name, expected: "a");
    similar_asserts::assert_eq!(actual: slice(&source, anchor.span), expected: "&a");
    similar_asserts::assert_eq!(actual: slice(&source, value.as_scalar().unwrap().content_span), expected: "v");
    let document = &stream.documents[0];
    let definition = document.anchor_definition(anchor.definition).unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, definition.node_span), expected: "!!str &a v");
    let alias_node = mapping_value(first_root(&stream), "other");
    let alias = alias_node.as_alias().unwrap();
    similar_asserts::assert_eq!(actual: alias.name, expected: "a");
    similar_asserts::assert_eq!(actual: slice(&source, alias_node.span), expected: "*a");
    let target = document.alias_target(alias).unwrap();
    similar_asserts::assert_eq!(actual: slice(&source, target.anchor_span), expected: "&a");
    similar_asserts::assert_eq!(actual: target.name, expected: "a");
}

#[test]
fn an_alias_resolves_to_the_most_recent_anchor_before_it() {
    let (source, stream, _) = parse(indoc! {r#"
        a: &x one
        b: *x
        c: &x two
        d: *x
    "#});
    let document = &stream.documents[0];
    let root = first_root(&stream);
    for (key, expected) in [("b", "&x one"), ("d", "&x two")] {
        let alias = mapping_value(root, key).as_alias().unwrap();
        similar_asserts::assert_eq!(
            actual: slice(&source, document.alias_target(alias).unwrap().node_span),
            expected: expected
        );
    }
    similar_asserts::assert_eq!(actual: document.anchor_definitions.len(), expected: 2);
}

#[test]
fn a_recursive_alias_points_at_the_enclosing_node() {
    let (source, stream, _) = parse("&a [b, *a]");
    let document = &stream.documents[0];
    let sequence = first_root(&stream).as_sequence().unwrap();
    let alias = sequence.items[1].as_alias().unwrap();
    similar_asserts::assert_eq!(
        actual: slice(&source, document.alias_target(alias).unwrap().node_span),
        expected: "&a [b, *a]"
    );
}

#[test]
fn an_undefined_alias_has_no_target() {
    let (_, stream, _) = parse("a: *missing");
    let alias = mapping_value(first_root(&stream), "a").as_alias().unwrap();
    similar_asserts::assert_eq!(actual: alias.anchor_definition, expected: None);
    similar_asserts::assert_eq!(actual: stream.documents[0].alias_target(alias), expected: None);
}

#[test]
fn anchors_do_not_cross_documents() {
    let (_, stream, diagnostics) = parse(indoc! {r#"
        a: &x 1
        ---
        b: *x
    "#});
    let codes = crate::common::codes(&diagnostics);
    similar_asserts::assert_eq!(actual: codes, expected: ["unused-anchor", "undefined-alias"]);
    similar_asserts::assert_eq!(actual: stream.documents[1].anchor_definitions.len(), expected: 0);
}

#[test]
fn merge_keys_are_ordinary_keys() {
    let (_, stream, diagnostics) = parse(indoc! {r#"
        base: &base
          a: 1
        job:
          <<: *base
          b: 2
    "#});
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: Vec::<String>::new());
    let job = mapping_value(first_root(&stream), "job")
        .as_mapping()
        .unwrap();
    let entries: Vec<_> = job
        .entries
        .iter()
        .map(|entry| {
            (
                entry.key.as_scalar().unwrap().value.as_str(),
                entry.value.as_alias().map(|alias| alias.name.as_str()),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: entries,
        expected: [("<<", Some("base")), ("b", None)]
    );
}

#[test]
fn duplicate_keys_are_kept_in_order() {
    let (_, stream, diagnostics) = parse(indoc! {r#"
        a: 1
        a: 2
    "#});
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: Vec::<String>::new());
    let values: Vec<_> = first_root(&stream)
        .as_mapping()
        .unwrap()
        .entries
        .iter()
        .map(|entry| entry.value.as_scalar().unwrap().value.clone())
        .collect();
    similar_asserts::assert_eq!(actual: values, expected: ["1", "2"]);
}

#[test]
fn node_accessors_return_only_their_kind() {
    let (_, stream, _) = parse(indoc! {r#"
        - a
        - [b]
        - {c: d}
        - *e
    "#});
    let items = &first_root(&stream).as_sequence().unwrap().items;
    let accessors: Vec<_> = items
        .iter()
        .map(|item| {
            [
                ("scalar", item.as_scalar().is_some()),
                ("sequence", item.as_sequence().is_some()),
                ("mapping", item.as_mapping().is_some()),
                ("alias", item.as_alias().is_some()),
            ]
            .into_iter()
            .filter_map(|(name, is_this_kind)| is_this_kind.then_some(name))
            .collect::<Vec<_>>()
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: accessors,
        expected: [["scalar"], ["sequence"], ["mapping"], ["alias"]]
    );
}

#[test]
fn verbatim_and_non_specific_tags_resolve_as_written() {
    let (_, stream, _) = parse(indoc! {r#"
        - !<tag:example.com,2000:x> a
        - ! b
        - !local c
    "#});
    let items = &first_root(&stream).as_sequence().unwrap().items;
    let tags: Vec<_> = items
        .iter()
        .map(|item| {
            let tag = item.properties.tag.as_ref().unwrap();
            (tag.notation.clone(), tag.resolved.clone())
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: tags,
        expected: [
            (
                TagNotation::Verbatim {
                    uri: "tag:example.com,2000:x".to_owned()
                },
                Some("tag:example.com,2000:x".to_owned())
            ),
            (TagNotation::NonSpecific, None),
            (
                TagNotation::Shorthand {
                    handle: "!".to_owned(),
                    suffix: "local".to_owned()
                },
                Some("!local".to_owned())
            ),
        ]
    );
}

#[test]
fn comments_are_recorded_with_their_placement_and_line() {
    let input = indoc! {r##"
        # leading
        key: value # trailing
          # indented
        list: [a, # in flow
          b]
        block: | # header
          # content
        text: "# not a comment" a#b
    "##};
    let (source, stream, _) = parse(input);
    let comments: Vec<_> = stream
        .comments
        .iter()
        .map(|comment| {
            (
                slice(&source, comment.span),
                comment.placement,
                comment.one_based_line,
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: comments,
        expected: [
            ("# leading", CommentPlacement::AloneOnLine, 1),
            ("# trailing", CommentPlacement::TrailingContent, 2),
            ("# indented", CommentPlacement::AloneOnLine, 3),
            ("# in flow", CommentPlacement::TrailingContent, 4),
            ("# header", CommentPlacement::TrailingContent, 6),
        ]
    );
    similar_asserts::assert_eq!(
        actual: slice(&source, stream.comments[1].text_span),
        expected: " trailing"
    );
    let comments_on_lines: Vec<_> = [3, 5, 99]
        .into_iter()
        .map(|one_based_line| {
            stream
                .comment_on_line(one_based_line)
                .map(|comment| slice(&source, comment.span))
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: comments_on_lines,
        expected: [Some("# indented"), None, None]
    );
    let block = mapping_value(first_root(&stream), "block")
        .as_scalar()
        .unwrap();
    similar_asserts::assert_eq!(actual: block.value, expected: "# content\n");
    let within: Vec<_> = stream
        .comments_within(first_root(&stream).span)
        .map(|comment| slice(&source, comment.span))
        .collect();
    similar_asserts::assert_eq!(
        actual: within,
        expected: ["# trailing", "# indented", "# in flow", "# header"]
    );
}

#[test]
fn comments_after_directives_and_document_markers_are_recorded() {
    let (source, stream, _) = parse(indoc! {r#"
        %YAML 1.2 # version
        --- # start
        a
        ... # end
    "#});
    let comments: Vec<_> = stream
        .comments
        .iter()
        .map(|comment| slice(&source, comment.span))
        .collect();
    similar_asserts::assert_eq!(actual: comments, expected: ["# version", "# start", "# end"]);
}

#[test]
fn documents_expose_markers_directives_and_spans() {
    let input = indoc! {r#"
        %YAML 1.2
        %TAG !e! tag:example.com,2000:
        %FOO bar
        ---
        !e!x a
        ...
    "#};
    let (source, stream, diagnostics) = parse(input);
    similar_asserts::assert_eq!(
        actual: crate::common::codes(&diagnostics),
        expected: ["unsupported-yaml-version", "unknown-directive"]
    );
    let document = &stream.documents[0];
    let directives: Vec<_> = document
        .directives
        .iter()
        .map(|directive| directive.kind.clone())
        .collect();
    similar_asserts::assert_eq!(
        actual: directives,
        expected: [
            DirectiveKind::YamlVersion { major: 1, minor: 2 },
            DirectiveKind::TagHandle {
                handle: "!e!".to_owned(),
                prefix: "tag:example.com,2000:".to_owned()
            },
            DirectiveKind::Reserved {
                name: "FOO".to_owned()
            },
        ]
    );
    similar_asserts::assert_eq!(actual: slice(&source, document.directives[2].span), expected: "%FOO bar");
    similar_asserts::assert_eq!(actual: slice(&source, document.start_marker.unwrap()), expected: "---");
    similar_asserts::assert_eq!(actual: slice(&source, document.end_marker.unwrap()), expected: "...");
    similar_asserts::assert_eq!(actual: slice(&source, document.span), expected: input.trim_end());
    similar_asserts::assert_eq!(
        actual: first_root(&stream)
            .properties
            .tag
            .as_ref()
            .unwrap()
            .resolved
            .as_deref(),
        expected: Some("tag:example.com,2000:x")
    );
}

#[test]
fn empty_streams_and_documents() {
    similar_asserts::assert_eq!(
        actual: events(""),
        expected: indoc! {r#"
        +STR
        -STR"#}
    );
    similar_asserts::assert_eq!(
        actual: crate::common::events_with_diagnostics("...\n"),
        expected: (
            indoc! {r#"
                +STR
                -STR"#}
            .to_owned(),
            vec!["document-end-marker-before-any-document".to_owned()]
        )
    );
    similar_asserts::assert_eq!(
        actual: events("---"),
        expected: indoc! {r#"
        +STR
        +DOC ---
        =VAL :
        -DOC
        -STR"#}
    );
    similar_asserts::assert_eq!(
        actual: events(indoc! {r#"
            ---
            ---
        "#}),
        expected: indoc! {r#"
            +STR
            +DOC ---
            =VAL :
            -DOC
            +DOC ---
            =VAL :
            -DOC
            -STR"#}
    );
    similar_asserts::assert_eq!(
        actual: events(indoc! {r#"
            a
            ...
            ...
        "#}),
        expected: indoc! {r#"
            +STR
            +DOC
            =VAL :a
            -DOC ...
            -STR"#}
    );
    similar_asserts::assert_eq!(
        actual: events(indoc! {r#"
            --- a
            --- b
        "#}),
        expected: indoc! {r#"
            +STR
            +DOC ---
            =VAL :a
            -DOC
            +DOC ---
            =VAL :b
            -DOC
            -STR"#}
    );
    let (source, stream, _) = parse("---\n");
    let document = &stream.documents[0];
    similar_asserts::assert_eq!(actual: slice(&source, document.span), expected: "---");
    assert!(document.root.as_scalar().unwrap().is_empty_node());
}

#[test]
fn a_byte_order_mark_is_recorded_and_skipped() {
    let (source, stream, diagnostics) = parse("\u{FEFF}a: 1\n");
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: Vec::<String>::new());
    similar_asserts::assert_eq!(
        actual: slice(&source, stream.byte_order_mark.unwrap()),
        expected: "\u{FEFF}"
    );
    let entry = &first_root(&stream).as_mapping().unwrap().entries[0];
    similar_asserts::assert_eq!(
        actual: (
            &source.text()[..entry.key.span.start().to_usize()],
            slice(&source, entry.key.span)
        ),
        expected: ("\u{FEFF}", "a")
    );
    let (_, without, _) = parse("a: 1");
    similar_asserts::assert_eq!(actual: without.byte_order_mark, expected: None);
    let (_, tab_after_mark, diagnostics) = parse("\u{FEFF}\ta");
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: ["tab-in-indentation"]);
    similar_asserts::assert_eq!(
        actual: first_root(&tab_after_mark).as_scalar().unwrap().value,
        expected: "a"
    );
}

#[test]
fn every_line_break_style_separates_lines() {
    for (input, block_scalar_source) in [
        (
            indoc! {r#"
                a: 1
                b: |
                  x
            "#},
            "|\n  x",
        ),
        (concat!("a: 1\r\n", "b: |\r\n", "  x\r\n",), "|\r\n  x"),
        ("a: 1\rb: |\r  x\r", "|\r  x"),
    ] {
        let (source, stream, diagnostics) = parse(input);
        similar_asserts::assert_eq!(
            actual: codes(&diagnostics),
            expected: Vec::<String>::new(),
            "{input:?}"
        );
        let b = mapping_value(first_root(&stream), "b");
        similar_asserts::assert_eq!(
            actual: (b.as_scalar().unwrap().value.as_str(), slice(&source, b.span)),
            expected: ("x\n", block_scalar_source),
            "{input:?}"
        );
    }
}

#[test]
fn scalar_styles_are_reported() {
    let (_, stream, _) = parse(indoc! {r#"
            - plain
            - 'single'
            - "double"
            - |
              literal
            - >-
              folded
        "#});
    let styles: Vec<_> = first_root(&stream)
        .as_sequence()
        .unwrap()
        .items
        .iter()
        .map(|item| match item.as_scalar().unwrap().style {
            ScalarStyle::Plain => "plain",
            ScalarStyle::SingleQuoted => "single",
            ScalarStyle::DoubleQuoted => "double",
            ScalarStyle::Literal(_) => "literal",
            ScalarStyle::Folded(_) => "folded",
        })
        .collect();
    similar_asserts::assert_eq!(actual: styles, expected: ["plain", "single", "double", "literal", "folded"]);
}

#[test]
fn a_github_workflow_parses_without_diagnostics() {
    let (source, stream, diagnostics) = parse(indoc! {r#"
        # CI workflow
        name: CI
        on:
          push:
            branches: [main, "release/**"]
          pull_request:
        defaults: &defaults
          shell: bash
        jobs:
          build:
            runs-on: ${{ matrix.os }}
            steps:
              - uses: actions/checkout@v4
              - name: Test
                run: |
                  echo "${{ github.ref }}"
                  make test
                env:
                  <<: *defaults
                  TOKEN: ${{ secrets.GITHUB_TOKEN }}
            strategy:
              matrix:
                os: [ubuntu-latest, windows-latest]
    "#});
    similar_asserts::assert_eq!(actual: codes(&diagnostics), expected: Vec::<String>::new());
    let jobs = mapping_value(first_root(&stream), "jobs");
    let steps = mapping_value(mapping_value(jobs, "build"), "steps")
        .as_sequence()
        .unwrap();
    let run = mapping_value(&steps.items[1], "run").as_scalar().unwrap();
    similar_asserts::assert_eq!(
        actual: run.value,
        expected: indoc! {r#"
            echo "${{ github.ref }}"
            make test
        "#}
    );
    let expression = run.value.find("${{").unwrap();
    let expression_span = run
        .source_map
        .source_span_of_decoded_range(expression..expression + "${{ github.ref }}".len())
        .unwrap();
    similar_asserts::assert_eq!(
        actual: slice(&source, expression_span),
        expected: "${{ github.ref }}"
    );
    let on = mapping_value(first_root(&stream), "on");
    let branches = mapping_value(mapping_value(on, "push"), "branches")
        .as_sequence()
        .unwrap();
    similar_asserts::assert_eq!(actual: branches.style, expected: CollectionStyle::Flow);
    similar_asserts::assert_eq!(
        actual: slice(&source, stream.comments[0].text_span),
        expected: " CI workflow"
    );
}
