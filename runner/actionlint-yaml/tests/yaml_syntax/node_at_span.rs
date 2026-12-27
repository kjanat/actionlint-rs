use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml::NodePathSegment;
use indoc::indoc;

use crate::common::parse;
use crate::common::slice;

#[derive(Debug, PartialEq, Eq)]
struct NodeMatch {
    document_index: usize,
    path: Vec<String>,
    node: String,
}

fn found(document_index: usize, path: &[&str], node: &str) -> Option<NodeMatch> {
    Some(NodeMatch {
        document_index,
        path: path.iter().map(|segment| (*segment).to_owned()).collect(),
        node: node.to_owned(),
    })
}

fn span_of(text: &str, searched: &str) -> Span {
    let start = text.find(searched).unwrap();
    Span::new(
        ByteOffset::from_usize(start).unwrap(),
        ByteOffset::from_usize(start + searched.len()).unwrap(),
    )
    .unwrap()
}

fn path_segment_text(source: &SourceText, segment: &NodePathSegment<'_>) -> String {
    match segment {
        NodePathSegment::KeyOfEntry { entry, .. } => {
            format!("key {}", slice(source, entry.key.span))
        }
        NodePathSegment::ValueOfEntry { entry, .. } => {
            format!("value of {}", slice(source, entry.key.span))
        }
        NodePathSegment::SequenceItem { item_index, .. } => format!("item {item_index}"),
    }
}

fn node_at(text: &str, span: Span) -> Option<NodeMatch> {
    let (source, stream, _) = parse(text);
    stream.node_at_span(span).map(|found| NodeMatch {
        document_index: found.document_index,
        path: found
            .path
            .iter()
            .map(|segment| path_segment_text(&source, segment))
            .collect(),
        node: slice(&source, found.node.span).to_owned(),
    })
}

fn node_at_text(text: &str, searched: &str) -> Option<NodeMatch> {
    node_at(text, span_of(text, searched))
}

#[test]
fn span_in_key_value_or_item_finds_innermost_node_and_path() {
    let text = indoc! {r#"
        jobs:
          test:
            steps:
              - run: first
              - if: a b c
        ---
        [later, *alias]
    "#};
    similar_asserts::assert_eq!(
        actual: ["b c", "if", "test", "later", "alias"].map(|searched| node_at_text(text, searched)),
        expected: [
            found(
                0,
                &["value of jobs", "value of test", "value of steps", "item 1", "value of if"],
                "a b c"
            ),
            found(
                0,
                &["value of jobs", "value of test", "value of steps", "item 1", "key if"],
                "if"
            ),
            found(0, &["value of jobs", "key test"], "test"),
            found(1, &["item 0"], "later"),
            found(1, &["item 1"], "*alias"),
        ]
    );
}

#[test]
fn span_over_or_between_children_finds_their_collection() {
    let mapping = indoc! {r#"
        a: 1
        b: 2"#};
    similar_asserts::assert_eq!(
        actual: [node_at_text(mapping, "1\nb"), node_at_text("k: [1, 2]", ", ")],
        expected: [found(0, &[], mapping), found(0, &["value of k"], "[1, 2]")]
    );
}

#[test]
fn span_outside_every_document_root_finds_no_node() {
    let text = indoc! {r#"
        a: b
        # trailing note
    "#};
    similar_asserts::assert_eq!(
        actual: [node_at_text(text, "trailing"), node_at("", Span::empty_at(ByteOffset::ZERO))],
        expected: [None, None]
    );
}

#[test]
fn empty_span_between_key_and_empty_value_finds_key() {
    let text = "{a, b}";
    similar_asserts::assert_eq!(
        actual: node_at(text, Span::empty_at(span_of(text, "a").end())),
        expected: found(0, &["key a"], "a")
    );
}

#[test]
fn node_is_inside_flow_collection_when_any_enclosing_collection_has_flow_style() {
    let text = indoc! {r#"
        block:
          - plain
        flow: {key: [nested]}
        [listed]: value
    "#};
    let (_, stream, _) = parse(text);
    let inside_a_flow_collection: Vec<_> =
        ["plain", "key", "nested", "listed", "value", "[listed]"]
            .into_iter()
            .filter(|searched| {
                stream
                    .node_at_span(span_of(text, searched))
                    .unwrap()
                    .is_inside_a_flow_collection()
            })
            .collect();
    similar_asserts::assert_eq!(
        actual: inside_a_flow_collection,
        expected: ["key", "nested", "listed"]
    );
}

#[test]
fn own_span_finds_each_key_value_and_item_of_long_collection() {
    const LENGTH: usize = 300;
    let mapping: String = (0..LENGTH)
        .map(|number| format!("key{number}: {{a: value{number}, b}}\n"))
        .collect();
    let items: String = (0..LENGTH)
        .map(|number| format!("- item{number}\n"))
        .collect();
    let not_found: Vec<String> = ["key", "value"]
        .map(|kind| (kind, &mapping))
        .into_iter()
        .chain([("item", &items)])
        .flat_map(|(kind, text)| {
            let (source, stream, _) = parse(text);
            (0..LENGTH)
                .map(|number| format!("{kind}{number}"))
                .filter(|wanted| {
                    let end = if kind == "key" { ":" } else { "" };
                    let start = text.find(&format!("{wanted}{end}")).unwrap();
                    let span = Span::between_offsets_saturating(start, start + wanted.len());
                    stream
                        .node_at_span(span)
                        .is_none_or(|found| slice(&source, found.node.span) != wanted)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    similar_asserts::assert_eq!(actual: not_found, expected: Vec::<String>::new());
}
