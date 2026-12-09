use actionlint::source_text::{SourceText, Span};
use actionlint_yaml_syntax::{Node, NodeKind, ScalarStyle, YamlStream, parse_yaml};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YamlPathSegment {
    Document(usize),
    KeyOfEntry(String),
    ValueOfEntry(String),
    SequenceItem(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnclosingScalar {
    pub style: ScalarStyle,
    pub source_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlNodeContext {
    pub path: Vec<YamlPathSegment>,
    pub enclosing_scalar: Option<EnclosingScalar>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindingSyntaxContext {
    YamlNode(YamlNodeContext),
    OutsideEveryYamlNode,
    OriginIsNotAWorkflowOrActionManifest,
}

impl FindingSyntaxContext {
    pub fn holds_in(&self, latest: Option<&ParsedYamlText<'_>>, span: Span) -> bool {
        match self {
            Self::OriginIsNotAWorkflowOrActionManifest => true,
            Self::YamlNode(_) | Self::OutsideEveryYamlNode => {
                latest.is_some_and(|parsed| parsed.context_of(span) == *self)
            }
        }
    }
}

pub struct ParsedYamlText<'text> {
    text: &'text str,
    stream: YamlStream,
}

impl<'text> ParsedYamlText<'text> {
    pub fn of_source(source: &'text SourceText) -> Self {
        Self {
            text: source.text(),
            stream: parse_yaml(source),
        }
    }

    pub fn context_of(&self, span: Span) -> FindingSyntaxContext {
        self.yaml_node_context(span)
            .map_or(FindingSyntaxContext::OutsideEveryYamlNode, |context| {
                FindingSyntaxContext::YamlNode(context)
            })
    }

    fn yaml_node_context(&self, span: Span) -> Option<YamlNodeContext> {
        let (index, document) = self
            .stream
            .documents
            .iter()
            .enumerate()
            .find(|(_, document)| document.root.span.contains_span(span))?;
        let mut path = vec![YamlPathSegment::Document(index)];
        let enclosing_scalar = self.descend(&document.root, span, &mut path);
        Some(YamlNodeContext {
            path,
            enclosing_scalar,
        })
    }

    fn source_text_of(&self, span: Span) -> String {
        self.text
            .get(span.start().to_usize()..span.end().to_usize())
            .unwrap_or_default()
            .to_owned()
    }

    fn key_text_of(&self, key: &Node) -> String {
        match &key.kind {
            NodeKind::Scalar(scalar) => scalar.value.clone(),
            NodeKind::Sequence(_)
            | NodeKind::Mapping(_)
            | NodeKind::Alias(_)
            | NodeKind::Omitted(_) => self.source_text_of(key.span),
        }
    }

    fn descend(
        &self,
        node: &Node,
        span: Span,
        path: &mut Vec<YamlPathSegment>,
    ) -> Option<EnclosingScalar> {
        match &node.kind {
            NodeKind::Scalar(scalar) => Some(EnclosingScalar {
                style: scalar.style,
                source_text: self.source_text_of(node.span),
            }),
            NodeKind::Mapping(mapping) => {
                for entry in &mapping.entries {
                    let key = self.key_text_of(&entry.key);
                    if entry.key.span.contains_span(span) {
                        path.push(YamlPathSegment::KeyOfEntry(key));
                        return self.descend(&entry.key, span, path);
                    }
                    if entry.value.span.contains_span(span) {
                        path.push(YamlPathSegment::ValueOfEntry(key));
                        return self.descend(&entry.value, span, path);
                    }
                }
                None
            }
            NodeKind::Sequence(sequence) => {
                let (index, item) = sequence
                    .items
                    .iter()
                    .enumerate()
                    .find(|(_, item)| item.span.contains_span(span))?;
                path.push(YamlPathSegment::SequenceItem(index));
                self.descend(item, span, path)
            }
            NodeKind::Alias(_) | NodeKind::Omitted(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use actionlint::source_text::{ByteOffset, SourceId};
    use actionlint_yaml_syntax::{BlockScalarChompingIndicator, BlockScalarHeader};
    use indoc::indoc;

    use super::*;

    fn context_of_text(text: &str, finding: &str) -> FindingSyntaxContext {
        let start = text.find(finding).unwrap();
        let span = Span::new(
            ByteOffset::from_usize(start).unwrap(),
            ByteOffset::from_usize(start + finding.len()).unwrap(),
        )
        .unwrap();
        let source = SourceText::new(SourceId::new(0), "", text).unwrap();
        ParsedYamlText::of_source(&source).context_of(span)
    }

    fn value(key: &str) -> YamlPathSegment {
        YamlPathSegment::ValueOfEntry(key.to_owned())
    }

    fn scalar(style: ScalarStyle, source_text: &str) -> Option<EnclosingScalar> {
        Some(EnclosingScalar {
            style,
            source_text: source_text.to_owned(),
        })
    }

    #[test]
    fn a_finding_in_a_value_records_the_keys_and_items_above_it_and_its_scalar() {
        similar_asserts::assert_eq!(
            actual: context_of_text(
                indoc! {r#"
                    jobs:
                      test:
                        steps:
                          - run: a
                          - if: ${{ x }}
                "#},
                "x"
            ),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                path: vec![
                    YamlPathSegment::Document(0),
                    value("jobs"),
                    value("test"),
                    value("steps"),
                    YamlPathSegment::SequenceItem(1),
                    value("if"),
                ],
                enclosing_scalar: scalar(ScalarStyle::Plain, "${{ x }}"),
            })
        );
    }

    #[test]
    fn a_finding_in_a_key_or_over_a_whole_entry_records_where_it_stops() {
        let text = indoc! {r#"
            on: push
            name: 'a b'
        "#};
        similar_asserts::assert_eq!(
            actual: context_of_text(text, "name"),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                path: vec![
                    YamlPathSegment::Document(0),
                    YamlPathSegment::KeyOfEntry("name".to_owned()),
                ],
                enclosing_scalar: scalar(ScalarStyle::Plain, "name"),
            })
        );
        similar_asserts::assert_eq!(
            actual: context_of_text(text, "a b"),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                path: vec![YamlPathSegment::Document(0), value("name")],
                enclosing_scalar: scalar(ScalarStyle::SingleQuoted, "'a b'"),
            })
        );
        similar_asserts::assert_eq!(
            actual: context_of_text(
                text,
                indoc! {r#"
                push
                name"#}
            ),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                path: vec![YamlPathSegment::Document(0)],
                enclosing_scalar: None,
            })
        );
    }

    #[test]
    fn a_block_scalar_records_its_header_and_its_indented_lines() {
        similar_asserts::assert_eq!(
            actual: context_of_text(
                indoc! {r#"
                run: |-
                  echo a
                  echo b
            "#},
                "echo b"
            ),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                path: vec![YamlPathSegment::Document(0), value("run")],
                enclosing_scalar: scalar(
                    ScalarStyle::Literal(BlockScalarHeader {
                        chomping: BlockScalarChompingIndicator::Strip,
                        explicit_indentation_indicator: None,
                    }),
                    indoc! {r#"
                        |-
                          echo a
                          echo b"#}
                ),
            })
        );
    }

    #[test]
    fn a_collection_key_is_named_by_its_source_and_an_alias_or_a_gap_has_no_scalar() {
        similar_asserts::assert_eq!(
            actual: context_of_text(
                indoc! {r#"
                ? [a, b]
                : c
            "#},
                "c"
            ),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                path: vec![
                    YamlPathSegment::Document(0),
                    YamlPathSegment::ValueOfEntry("[a, b]".to_owned()),
                ],
                enclosing_scalar: scalar(ScalarStyle::Plain, "c"),
            })
        );
        similar_asserts::assert_eq!(
            actual: context_of_text(
                indoc! {r#"
                a: &x [1]
                b: *x
            "#},
                "*x"
            ),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                path: vec![YamlPathSegment::Document(0), value("b")],
                enclosing_scalar: None,
            })
        );
        similar_asserts::assert_eq!(
            actual: context_of_text("a: [1, 2]\n", ", "),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                path: vec![YamlPathSegment::Document(0), value("a")],
                enclosing_scalar: None,
            })
        );
        similar_asserts::assert_eq!(
            actual: context_of_text(
                indoc! {r#"
                a: b
                # trailing note
            "#},
                "trailing"
            ),
            expected: FindingSyntaxContext::OutsideEveryYamlNode
        );
    }
}
