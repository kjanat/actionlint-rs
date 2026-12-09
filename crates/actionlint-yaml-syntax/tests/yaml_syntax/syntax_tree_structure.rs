use actionlint_source_text::ColumnUnit;
use actionlint_yaml_syntax::{
    CollectionStyle, CommentPlacement, DirectiveKind, NodeKind, ScalarStyle, TagNotation,
};
use indoc::indoc;

use crate::common::{events, first_root, mapping_value, parse, slice};

#[test]
fn keys_values_and_indicators_have_spans() {
    let (source, stream, diagnostics) = parse(indoc! {r#"
        ? explicit
        : 1
        implicit: 2
    "#});
    assert!(diagnostics.is_empty());
    let mapping = first_root(&stream).as_mapping().unwrap();
    assert_eq!(mapping.style, CollectionStyle::Block);
    let explicit = &mapping.entries[0];
    assert_eq!(
        slice(&source, explicit.explicit_key_indicator.unwrap()),
        "?"
    );
    assert_eq!(slice(&source, explicit.key.span), "explicit");
    assert_eq!(slice(&source, explicit.value_indicator.unwrap()), ":");
    assert_eq!(slice(&source, explicit.value.span), "1");
    let implicit = &mapping.entries[1];
    assert_eq!(implicit.explicit_key_indicator, None);
    assert_eq!(slice(&source, implicit.key.span), "implicit");
    assert_eq!(slice(&source, implicit.value.span), "2");
    assert_eq!(
        slice(&source, first_root(&stream).span),
        indoc! {r#"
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
    assert_eq!(without_indicator.value_indicator, None);
    assert!(without_indicator.value.span.is_empty());
    assert_eq!(
        without_indicator.value.span.start(),
        without_indicator.key.span.end()
    );
    assert_eq!(slice(&source, first_root(&stream).span), "{a, b: }");
}

#[test]
fn properties_have_spans_and_the_node_span_starts_at_the_first_property() {
    let (source, stream, _) = parse(indoc! {r#"
        k: !!str &a v
        other: *a
    "#});
    let value = mapping_value(first_root(&stream), "k");
    assert_eq!(slice(&source, value.span), "!!str &a v");
    let tag = value.properties.tag.as_ref().unwrap();
    assert_eq!(slice(&source, tag.span), "!!str");
    assert_eq!(
        tag.notation,
        TagNotation::Shorthand {
            handle: "!!".to_owned(),
            suffix: "str".to_owned()
        }
    );
    assert_eq!(tag.resolved.as_deref(), Some("tag:yaml.org,2002:str"));
    let anchor = value.properties.anchor.as_ref().unwrap();
    assert_eq!(anchor.name, "a");
    assert_eq!(slice(&source, anchor.span), "&a");
    assert_eq!(slice(&source, value.as_scalar().unwrap().content_span), "v");
    let document = &stream.documents[0];
    let definition = document.anchor_definition(anchor.definition).unwrap();
    assert_eq!(slice(&source, definition.node_span), "!!str &a v");
    let alias_node = mapping_value(first_root(&stream), "other");
    let alias = alias_node.as_alias().unwrap();
    assert_eq!(alias.name, "a");
    assert_eq!(slice(&source, alias_node.span), "*a");
    let target = document.alias_target(alias).unwrap();
    assert_eq!(slice(&source, target.anchor_span), "&a");
    assert_eq!(target.name, "a");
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
        assert_eq!(
            slice(&source, document.alias_target(alias).unwrap().node_span),
            expected
        );
    }
    assert_eq!(document.anchor_definitions.len(), 2);
}

#[test]
fn a_recursive_alias_points_at_the_enclosing_node() {
    let (source, stream, _) = parse("&a [b, *a]");
    let document = &stream.documents[0];
    let sequence = first_root(&stream).as_sequence().unwrap();
    let alias = sequence.items[1].as_alias().unwrap();
    assert_eq!(
        slice(&source, document.alias_target(alias).unwrap().node_span),
        "&a [b, *a]"
    );
}

#[test]
fn an_undefined_alias_has_no_target() {
    let (_, stream, _) = parse("a: *missing");
    let alias = mapping_value(first_root(&stream), "a").as_alias().unwrap();
    assert_eq!(alias.anchor_definition, None);
    assert_eq!(stream.documents[0].alias_target(alias), None);
}

#[test]
fn anchors_do_not_cross_documents() {
    let (_, stream, diagnostics) = parse(indoc! {r#"
        a: &x 1
        ---
        b: *x
    "#});
    let codes = crate::common::codes(&diagnostics);
    assert_eq!(codes, ["unused-anchor", "undefined-alias"]);
    assert_eq!(stream.documents[1].anchor_definitions.len(), 0);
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
    assert!(diagnostics.is_empty());
    let job = mapping_value(first_root(&stream), "job")
        .as_mapping()
        .unwrap();
    assert_eq!(job.entries[0].key.as_scalar().unwrap().value, "<<");
    assert!(job.entries[0].value.as_alias().is_some());
    assert_eq!(job.entries.len(), 2);
}

#[test]
fn duplicate_keys_are_kept_in_order() {
    let (_, stream, diagnostics) = parse(indoc! {r#"
        a: 1
        a: 2
    "#});
    assert!(diagnostics.is_empty());
    let values: Vec<_> = first_root(&stream)
        .as_mapping()
        .unwrap()
        .entries
        .iter()
        .map(|entry| entry.value.as_scalar().unwrap().value.clone())
        .collect();
    assert_eq!(values, ["1", "2"]);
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
    assert!(items[0].as_scalar().is_some() && items[0].as_sequence().is_none());
    assert!(items[1].as_sequence().is_some() && items[1].as_mapping().is_none());
    assert!(items[2].as_mapping().is_some() && items[2].as_alias().is_none());
    assert!(items[3].as_alias().is_some() && items[3].as_scalar().is_none());
    assert!(matches!(items[3].kind, NodeKind::Alias(_)));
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
    assert_eq!(
        tags,
        [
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
    assert_eq!(
        comments,
        [
            ("# leading", CommentPlacement::AloneOnLine, 1),
            ("# trailing", CommentPlacement::TrailingContent, 2),
            ("# indented", CommentPlacement::AloneOnLine, 3),
            ("# in flow", CommentPlacement::TrailingContent, 4),
            ("# header", CommentPlacement::TrailingContent, 6),
        ]
    );
    assert_eq!(slice(&source, stream.comments[1].text_span), " trailing");
    assert_eq!(
        slice(&source, stream.comment_on_line(3).unwrap().span),
        "# indented"
    );
    assert!(stream.comment_on_line(5).is_none());
    assert!(stream.comment_on_line(99).is_none());
    let block = mapping_value(first_root(&stream), "block")
        .as_scalar()
        .unwrap();
    assert_eq!(block.value, "# content\n");
    let within: Vec<_> = stream
        .comments_within(first_root(&stream).span)
        .map(|comment| slice(&source, comment.span))
        .collect();
    assert_eq!(
        within,
        ["# trailing", "# indented", "# in flow", "# header"]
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
    assert_eq!(comments, ["# version", "# start", "# end"]);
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
    assert_eq!(
        crate::common::codes(&diagnostics),
        ["unsupported-yaml-version", "unknown-directive"]
    );
    let document = &stream.documents[0];
    let directives: Vec<_> = document
        .directives
        .iter()
        .map(|directive| directive.kind.clone())
        .collect();
    assert_eq!(
        directives,
        [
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
    assert_eq!(slice(&source, document.directives[2].span), "%FOO bar");
    assert_eq!(slice(&source, document.start_marker.unwrap()), "---");
    assert_eq!(slice(&source, document.end_marker.unwrap()), "...");
    assert_eq!(slice(&source, document.span), input.trim_end());
    assert_eq!(
        first_root(&stream)
            .properties
            .tag
            .as_ref()
            .unwrap()
            .resolved
            .as_deref(),
        Some("tag:example.com,2000:x")
    );
}

#[test]
fn empty_streams_and_documents() {
    assert_eq!(
        events(""),
        indoc! {r#"
        +STR
        -STR"#}
    );
    assert_eq!(
        crate::common::events_with_diagnostics("...\n"),
        (
            indoc! {r#"
                +STR
                -STR"#}
            .to_owned(),
            vec!["document-end-marker-before-any-document".to_owned()]
        )
    );
    assert_eq!(
        events("---"),
        indoc! {r#"
        +STR
        +DOC ---
        =VAL :
        -DOC
        -STR"#}
    );
    assert_eq!(
        events(indoc! {r#"
            ---
            ---
        "#}),
        indoc! {r#"
            +STR
            +DOC ---
            =VAL :
            -DOC
            +DOC ---
            =VAL :
            -DOC
            -STR"#}
    );
    assert_eq!(
        events(indoc! {r#"
            a
            ...
            ...
        "#}),
        indoc! {r#"
            +STR
            +DOC
            =VAL :a
            -DOC ...
            -STR"#}
    );
    assert_eq!(
        events(indoc! {r#"
            --- a
            --- b
        "#}),
        indoc! {r#"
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
    assert_eq!(slice(&source, document.span), "---");
    assert!(document.root.as_scalar().unwrap().is_empty_node());
}

#[test]
fn a_byte_order_mark_is_recorded_and_skipped() {
    let (source, stream, diagnostics) = parse("\u{FEFF}a: 1\n");
    assert!(diagnostics.is_empty());
    assert_eq!(slice(&source, stream.byte_order_mark.unwrap()), "\u{FEFF}");
    let entry = &first_root(&stream).as_mapping().unwrap().entries[0];
    assert_eq!(slice(&source, entry.key.span), "a");
    assert_eq!(entry.key.span.start().to_usize(), 3);
    let (_, without, _) = parse("a: 1");
    assert_eq!(without.byte_order_mark, None);
    let (_, tab_after_mark, diagnostics) = parse("\u{FEFF}\ta");
    assert_eq!(crate::common::codes(&diagnostics), ["tab-in-indentation"]);
    assert_eq!(first_root(&tab_after_mark).as_scalar().unwrap().value, "a");
}

#[test]
fn every_line_break_style_separates_lines() {
    for input in [
        indoc! {r#"
            a: 1
            b: |
              x
        "#},
        concat!("a: 1\r\n", "b: |\r\n", "  x\r\n",),
        "a: 1\rb: |\r  x\r",
    ] {
        let (source, stream, diagnostics) = parse(input);
        assert!(diagnostics.is_empty(), "{input:?}");
        let b = mapping_value(first_root(&stream), "b");
        assert_eq!(b.as_scalar().unwrap().value, "x\n", "{input:?}");
        let position = source
            .line_column(b.span.start(), ColumnUnit::Utf8Bytes)
            .unwrap();
        assert_eq!(
            (position.one_based_line, position.one_based_column),
            (2, 4),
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
    assert_eq!(styles, ["plain", "single", "double", "literal", "folded"]);
}

#[test]
fn a_github_workflow_parses_without_diagnostics() {
    let input = include_str!("../fixtures/workflow.yml");
    let (source, stream, diagnostics) = parse(input);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let jobs = mapping_value(first_root(&stream), "jobs");
    let steps = mapping_value(mapping_value(jobs, "build"), "steps")
        .as_sequence()
        .unwrap();
    let run = mapping_value(&steps.items[1], "run").as_scalar().unwrap();
    assert_eq!(
        run.value,
        indoc! {r#"
        echo "${{ github.ref }}"
        make test
    "#}
    );
    let expression = run.value.find("${{").unwrap();
    let offset = run
        .source_map
        .source_offset_of_decoded_offset(expression)
        .unwrap();
    let position = source
        .line_column(offset, ColumnUnit::UnicodeScalarValues)
        .unwrap();
    assert_eq!(
        (position.one_based_line, position.one_based_column),
        (16, 17)
    );
    let on = mapping_value(first_root(&stream), "on");
    let branches = mapping_value(mapping_value(on, "push"), "branches")
        .as_sequence()
        .unwrap();
    assert_eq!(branches.style, CollectionStyle::Flow);
    assert_eq!(
        slice(&source, stream.comment_on_line(1).unwrap().text_span),
        " CI workflow"
    );
}
