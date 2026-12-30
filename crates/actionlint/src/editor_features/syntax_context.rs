use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml::Node;
use actionlint_yaml::NodeKind;
use actionlint_yaml::NodePathSegment;
use actionlint_yaml::ScalarStyle;
use actionlint_yaml::YamlStream;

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
    pub inside_alias_target: bool,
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
    pub fn holds_in(&self, latest: Option<ParsedYamlText<'_>>, span: Span) -> bool {
        match self {
            Self::OriginIsNotAWorkflowOrActionManifest => true,
            Self::YamlNode(_) | Self::OutsideEveryYamlNode => {
                latest.is_some_and(|parsed| parsed.context_of(span) == *self)
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct ParsedYamlText<'text> {
    text: &'text str,
    stream: &'text YamlStream,
}

impl<'text> ParsedYamlText<'text> {
    pub fn new(source: &'text SourceText, stream: &'text YamlStream) -> Self {
        Self {
            text: source.text(),
            stream,
        }
    }

    pub fn context_of(&self, span: Span) -> FindingSyntaxContext {
        let Some(found) = self.stream.node_at_span(span) else {
            return FindingSyntaxContext::OutsideEveryYamlNode;
        };
        FindingSyntaxContext::YamlNode(YamlNodeContext {
            inside_alias_target: found.inside_alias_target,
            path: std::iter::once(YamlPathSegment::Document(found.document_index))
                .chain(found.path.iter().map(|segment| self.path_segment(segment)))
                .collect(),
            enclosing_scalar: found.node.as_scalar().map(|scalar| EnclosingScalar {
                style: scalar.style,
                source_text: self.source_text_of(found.node.span),
            }),
        })
    }

    fn path_segment(&self, segment: &NodePathSegment<'_>) -> YamlPathSegment {
        match segment {
            NodePathSegment::KeyOfEntry { entry, .. } => {
                YamlPathSegment::KeyOfEntry(self.key_text_of(&entry.key))
            }
            NodePathSegment::ValueOfEntry { entry, .. } => {
                YamlPathSegment::ValueOfEntry(self.key_text_of(&entry.key))
            }
            NodePathSegment::SequenceItem { item_index, .. } => {
                YamlPathSegment::SequenceItem(*item_index)
            }
        }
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
}

#[cfg(test)]
mod tests {
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_yaml::BlockScalarChompingIndicator;
    use actionlint_yaml::BlockScalarHeader;
    use actionlint_yaml::parse_yaml;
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
        ParsedYamlText::new(&source, &parse_yaml(&source)).context_of(span)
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
    fn finding_in_value_records_enclosing_keys_items_and_scalar() {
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
                inside_alias_target: false,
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
                inside_alias_target: false,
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
                inside_alias_target: false,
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
                inside_alias_target: false,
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
                inside_alias_target: false,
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
    fn collection_key_takes_name_from_source_and_alias_or_gap_has_no_scalar() {
        similar_asserts::assert_eq!(
            actual: context_of_text(
                indoc! {r#"
                ? [a, b]
                : c
            "#},
                "c"
            ),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                inside_alias_target: false,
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
                inside_alias_target: false,
                path: vec![YamlPathSegment::Document(0), value("b")],
                enclosing_scalar: None,
            })
        );
        similar_asserts::assert_eq!(
            actual: context_of_text("a: [1, 2]\n", ", "),
            expected: FindingSyntaxContext::YamlNode(YamlNodeContext {
                inside_alias_target: false,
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
