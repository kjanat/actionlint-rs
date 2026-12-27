use actionlint_diagnostics::source_text::Span;

use crate::parser::Parser;
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::CollectionStyle;
use crate::syntax_tree::MappingEntry;
use crate::syntax_tree::MappingKeyOrigin;
use crate::syntax_tree::MappingNode;
use crate::syntax_tree::Node;
use crate::syntax_tree::NodeKind;
use crate::syntax_tree::NodeProperties;
use crate::syntax_tree::SequenceNode;
use crate::tokens::TokenKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlowEntrySeparator {
    Present,
    Missing,
}

fn mapping_entry_end(entry: &MappingEntry) -> usize {
    entry
        .key
        .span
        .end()
        .max(entry.value.span.end())
        .max(
            entry
                .value_indicator
                .map_or(entry.key.span.end(), Span::end),
        )
        .to_usize()
}

impl Parser<'_> {
    fn parse_mapping_entry_after_key(
        &mut self,
        explicit_key_indicator: Option<Span>,
        key: Node,
        key_origin: MappingKeyOrigin,
        indentless_sequence_allowed: bool,
    ) -> MappingEntry {
        let (value_indicator, value) = if matches!(self.peek(), TokenKind::Value) {
            let indicator = self.take().span;
            (
                Some(indicator),
                self.parse_node(indentless_sequence_allowed),
            )
        } else {
            (None, self.empty_node_at(key.span.end().to_usize()))
        };
        MappingEntry {
            explicit_key_indicator,
            key,
            key_origin,
            value_indicator,
            value,
        }
    }

    fn parse_mapping_entry(&mut self, indentless_sequence_allowed: bool) -> MappingEntry {
        match self.peek() {
            TokenKind::Key { explicit } => {
                let explicit = *explicit;
                let indicator = self.take().span;
                let key = self.parse_node(indentless_sequence_allowed);
                self.parse_mapping_entry_after_key(
                    explicit.then_some(indicator),
                    key,
                    MappingKeyOrigin::WrittenInTheSource,
                    indentless_sequence_allowed,
                )
            }
            TokenKind::StreamStart
            | TokenKind::StreamEnd
            | TokenKind::Directive(_)
            | TokenKind::DocumentStart
            | TokenKind::DocumentEnd
            | TokenKind::BlockSequenceStart
            | TokenKind::BlockMappingStart
            | TokenKind::BlockEnd
            | TokenKind::FlowSequenceStart
            | TokenKind::FlowSequenceEnd
            | TokenKind::FlowMappingStart
            | TokenKind::FlowMappingEnd
            | TokenKind::BlockEntry
            | TokenKind::FlowEntry
            | TokenKind::Value
            | TokenKind::Alias(_)
            | TokenKind::Anchor(_)
            | TokenKind::Tag(_)
            | TokenKind::Scalar(_) => {
                let span = self.peek_span();
                // YamlDotNet 5.3.0 rejects `U+003A` where a key has to start.
                //
                // - Block mapping: [`Parser.cs`, lines 683 to 711][block-mapping-key]
                // - Flow sequence: [`Parser.cs`, lines 788 to 799][flow-sequence-key]
                // - Flow mapping: [`Parser.cs`, lines 896 to 915][flow-mapping-key]
                //
                // [block-mapping-key]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L683-L711
                // [flow-sequence-key]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L788-L799
                // [flow-mapping-key]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L896-L915
                self.report_unless_reported_at(
                    YamlSyntaxProblemKind::ValueIndicatorWithoutKey,
                    span,
                );
                let key = self.empty_node_at(span.start().to_usize());
                self.parse_mapping_entry_after_key(
                    None,
                    key,
                    MappingKeyOrigin::SuppliedByErrorRecovery,
                    indentless_sequence_allowed,
                )
            }
        }
    }

    pub(super) fn parse_block_mapping(&mut self) -> (NodeKind, Span) {
        let start = self.take().span.start().to_usize();
        let mut entries: Vec<MappingEntry> = Vec::new();
        while !self.node_count_limit_exceeded && !self.peek().ends_document() {
            match self.peek() {
                TokenKind::BlockEnd => {
                    self.take();
                    break;
                }
                TokenKind::Key { .. } | TokenKind::Value => {
                    entries.push(self.parse_mapping_entry(true))
                }
                TokenKind::BlockMappingStart => {
                    let span = self.peek_span();
                    self.report(YamlSyntaxProblemKind::BadIndentation, span);
                    if let NodeKind::Mapping(nested) = self.parse_node(true).kind {
                        entries.extend(nested.entries);
                    }
                }
                kind @ (TokenKind::StreamStart
                | TokenKind::StreamEnd
                | TokenKind::Directive(_)
                | TokenKind::DocumentStart
                | TokenKind::DocumentEnd
                | TokenKind::BlockSequenceStart
                | TokenKind::FlowSequenceStart
                | TokenKind::FlowSequenceEnd
                | TokenKind::FlowMappingStart
                | TokenKind::FlowMappingEnd
                | TokenKind::BlockEntry
                | TokenKind::FlowEntry
                | TokenKind::Alias(_)
                | TokenKind::Anchor(_)
                | TokenKind::Tag(_)
                | TokenKind::Scalar(_)) => {
                    if kind.starts_node() {
                        let span = self.peek_span();
                        self.report(YamlSyntaxProblemKind::MissingMappingValueIndicator, span);
                        let key = self.parse_node(true);
                        entries.push(self.parse_mapping_entry_after_key(
                            None,
                            key,
                            MappingKeyOrigin::WrittenInTheSource,
                            true,
                        ));
                    } else {
                        let found = kind.category();
                        let span = self.take().span;
                        self.report(YamlSyntaxProblemKind::UnexpectedToken { found }, span);
                    }
                }
            }
        }
        let end = entries.iter().map(mapping_entry_end).max().unwrap_or(start);
        (
            NodeKind::Mapping(MappingNode {
                style: CollectionStyle::Block,
                entries,
            }),
            Span::between_offsets_saturating(start, end),
        )
    }

    pub(super) fn parse_block_sequence(&mut self) -> (NodeKind, Span) {
        let start = self.take().span.start().to_usize();
        let mut items: Vec<Node> = Vec::new();
        let mut end = start;
        while !self.node_count_limit_exceeded && !self.peek().ends_document() {
            match self.peek() {
                TokenKind::BlockEnd => {
                    self.take();
                    break;
                }
                TokenKind::BlockEntry => {
                    end = self.take().span.end().to_usize();
                    let item = self.parse_node(false);
                    end = end.max(item.span.end().to_usize());
                    items.push(item);
                }
                kind @ (TokenKind::StreamStart
                | TokenKind::StreamEnd
                | TokenKind::Directive(_)
                | TokenKind::DocumentStart
                | TokenKind::DocumentEnd
                | TokenKind::BlockSequenceStart
                | TokenKind::BlockMappingStart
                | TokenKind::FlowSequenceStart
                | TokenKind::FlowSequenceEnd
                | TokenKind::FlowMappingStart
                | TokenKind::FlowMappingEnd
                | TokenKind::FlowEntry
                | TokenKind::Key { .. }
                | TokenKind::Value
                | TokenKind::Alias(_)
                | TokenKind::Anchor(_)
                | TokenKind::Tag(_)
                | TokenKind::Scalar(_)) => {
                    if kind.starts_node() {
                        let span = self.peek_span();
                        self.report(YamlSyntaxProblemKind::MissingSequenceEntryIndicator, span);
                        let item = self.parse_node(false);
                        end = end.max(item.span.end().to_usize());
                        items.push(item);
                    } else {
                        let found = kind.category();
                        let span = self.take().span;
                        self.report(YamlSyntaxProblemKind::UnexpectedToken { found }, span);
                    }
                }
            }
        }
        (
            NodeKind::Sequence(SequenceNode {
                style: CollectionStyle::Block,
                items,
            }),
            Span::between_offsets_saturating(start, end),
        )
    }

    pub(super) fn parse_indentless_sequence(&mut self) -> (NodeKind, Span) {
        let start = self.peek_span().start().to_usize();
        let mut items: Vec<Node> = Vec::new();
        let mut end = start;
        while !self.node_count_limit_exceeded && matches!(self.peek(), TokenKind::BlockEntry) {
            end = self.take().span.end().to_usize();
            let item = self.parse_node(false);
            end = end.max(item.span.end().to_usize());
            items.push(item);
        }
        (
            NodeKind::Sequence(SequenceNode {
                style: CollectionStyle::Block,
                items,
            }),
            Span::between_offsets_saturating(start, end),
        )
    }

    fn parse_flow_pair(&mut self) -> Node {
        let start = self.peek_span().start().to_usize();
        let entry = self.parse_mapping_entry(false);
        let end = mapping_entry_end(&entry);
        let span = Span::between_offsets_saturating(start, end);
        self.count_node(span);
        Node {
            span,
            properties: NodeProperties::default(),
            kind: NodeKind::Mapping(MappingNode {
                style: CollectionStyle::Flow,
                entries: vec![entry],
            }),
        }
    }

    fn expect_flow_entry_separator(&mut self, closing: &TokenKind) -> FlowEntrySeparator {
        if self.node_count_limit_exceeded {
            return FlowEntrySeparator::Present;
        }
        match self.peek() {
            TokenKind::FlowEntry => {
                self.take();
                FlowEntrySeparator::Present
            }
            kind if kind == closing => FlowEntrySeparator::Present,
            TokenKind::StreamStart
            | TokenKind::StreamEnd
            | TokenKind::Directive(_)
            | TokenKind::DocumentStart
            | TokenKind::DocumentEnd
            | TokenKind::BlockSequenceStart
            | TokenKind::BlockMappingStart
            | TokenKind::BlockEnd
            | TokenKind::FlowSequenceStart
            | TokenKind::FlowSequenceEnd
            | TokenKind::FlowMappingStart
            | TokenKind::FlowMappingEnd
            | TokenKind::BlockEntry
            | TokenKind::Key { .. }
            | TokenKind::Value
            | TokenKind::Alias(_)
            | TokenKind::Anchor(_)
            | TokenKind::Tag(_)
            | TokenKind::Scalar(_) => {
                let span = self.peek_span();
                self.report(YamlSyntaxProblemKind::MissingFlowEntrySeparator, span);
                FlowEntrySeparator::Missing
            }
        }
    }

    pub(super) fn parse_flow_sequence(&mut self) -> (NodeKind, Span) {
        let start = self.take().span.start().to_usize();
        let mut items: Vec<Node> = Vec::new();
        while !self.node_count_limit_exceeded && !self.peek().ends_document() {
            match self.peek() {
                TokenKind::FlowSequenceEnd => {
                    self.take();
                    break;
                }
                TokenKind::Key { .. } | TokenKind::Value => {
                    let pair = self.parse_flow_pair();
                    items.push(pair);
                }
                kind @ (TokenKind::StreamStart
                | TokenKind::StreamEnd
                | TokenKind::Directive(_)
                | TokenKind::DocumentStart
                | TokenKind::DocumentEnd
                | TokenKind::BlockSequenceStart
                | TokenKind::BlockMappingStart
                | TokenKind::BlockEnd
                | TokenKind::FlowSequenceStart
                | TokenKind::FlowMappingStart
                | TokenKind::FlowMappingEnd
                | TokenKind::BlockEntry
                | TokenKind::FlowEntry
                | TokenKind::Alias(_)
                | TokenKind::Anchor(_)
                | TokenKind::Tag(_)
                | TokenKind::Scalar(_)) => {
                    if kind.starts_node() {
                        let item = self.parse_node(false);
                        items.push(item);
                    } else {
                        let found = kind.category();
                        let span = self.take().span;
                        self.report(YamlSyntaxProblemKind::UnexpectedToken { found }, span);
                        continue;
                    }
                }
            }
            self.expect_flow_entry_separator(&TokenKind::FlowSequenceEnd);
        }
        (
            NodeKind::Sequence(SequenceNode {
                style: CollectionStyle::Flow,
                items,
            }),
            Span::between_offsets_saturating(start, self.previous_token_end.max(start)),
        )
    }

    pub(super) fn parse_flow_mapping(&mut self) -> (NodeKind, Span) {
        let start = self.take().span.start().to_usize();
        let mut entries: Vec<MappingEntry> = Vec::new();
        let mut separator_before_entry = FlowEntrySeparator::Present;
        while !self.node_count_limit_exceeded && !self.peek().ends_document() {
            match self.peek() {
                TokenKind::FlowMappingEnd => {
                    self.take();
                    break;
                }
                TokenKind::Key { .. } | TokenKind::Value => {
                    entries.push(self.parse_mapping_entry(false))
                }
                kind @ (TokenKind::StreamStart
                | TokenKind::StreamEnd
                | TokenKind::Directive(_)
                | TokenKind::DocumentStart
                | TokenKind::DocumentEnd
                | TokenKind::BlockSequenceStart
                | TokenKind::BlockMappingStart
                | TokenKind::BlockEnd
                | TokenKind::FlowSequenceStart
                | TokenKind::FlowSequenceEnd
                | TokenKind::FlowMappingStart
                | TokenKind::BlockEntry
                | TokenKind::FlowEntry
                | TokenKind::Alias(_)
                | TokenKind::Anchor(_)
                | TokenKind::Tag(_)
                | TokenKind::Scalar(_)) => {
                    if kind.starts_node() {
                        let key = self.parse_node(false);
                        if separator_before_entry == FlowEntrySeparator::Present
                            && matches!(self.peek(), TokenKind::Value)
                        {
                            // YamlDotNet 5.3.0 gives an entry without a key token an empty value,
                            // and then rejects the `U+003A` that follows for a missing separator.
                            //
                            // - The empty value: [`Parser.cs`, lines 911 to 915][empty-value]
                            // - The missing separator: [`Parser.cs`, lines 883 to 893][separator]
                            //
                            // [empty-value]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L911-L915
                            // [separator]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L883-L893
                            let span = self.peek_span();
                            self.report(YamlSyntaxProblemKind::MissingFlowEntrySeparator, span);
                        }
                        entries.push(self.parse_mapping_entry_after_key(
                            None,
                            key,
                            MappingKeyOrigin::WrittenInTheSource,
                            false,
                        ));
                    } else {
                        let found = kind.category();
                        let span = self.take().span;
                        self.report(YamlSyntaxProblemKind::UnexpectedToken { found }, span);
                        continue;
                    }
                }
            }
            separator_before_entry = self.expect_flow_entry_separator(&TokenKind::FlowMappingEnd);
        }
        (
            NodeKind::Mapping(MappingNode {
                style: CollectionStyle::Flow,
                entries,
            }),
            Span::between_offsets_saturating(start, self.previous_token_end.max(start)),
        )
    }
}
