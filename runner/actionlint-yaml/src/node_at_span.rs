use actionlint_diagnostics::source_text::Span;
use actionlint_diagnostics::source_text::positions_between;

use crate::syntax_tree::CollectionStyle;
use crate::syntax_tree::MappingEntry;
use crate::syntax_tree::MappingNode;
use crate::syntax_tree::Node;
use crate::syntax_tree::NodeKind;
use crate::syntax_tree::SequenceNode;
use crate::syntax_tree::YamlStream;

/// The innermost node that covers a span, with the way to it from the root of its document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeAtSpan<'stream> {
    pub document_index: usize,
    /// An alias refers to this node or an enclosing collection.
    pub inside_alias_target: bool,
    /// The collections around `node`, outermost first. Empty when `node` is the root.
    pub path: Vec<NodePathSegment<'stream>>,
    pub node: &'stream Node,
}

impl NodeAtSpan<'_> {
    pub fn is_inside_a_flow_collection(&self) -> bool {
        self.path
            .iter()
            .any(|segment| segment.collection_style() == CollectionStyle::Flow)
    }
}

/// One collection on the way to a node, and the child that the way continues with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodePathSegment<'stream> {
    KeyOfEntry {
        mapping: &'stream MappingNode,
        entry: &'stream MappingEntry,
    },
    ValueOfEntry {
        mapping: &'stream MappingNode,
        entry: &'stream MappingEntry,
    },
    SequenceItem {
        sequence: &'stream SequenceNode,
        item_index: usize,
    },
}

impl NodePathSegment<'_> {
    pub fn collection_style(&self) -> CollectionStyle {
        match self {
            Self::KeyOfEntry { mapping, .. } | Self::ValueOfEntry { mapping, .. } => mapping.style,
            Self::SequenceItem { sequence, .. } => sequence.style,
        }
    }
}

impl YamlStream {
    /// Finds the innermost node whose span contains `span`.
    ///
    /// The first node in source order wins where two neighbours both contain an empty span.
    /// `None` when no document root contains `span`, such as for a span in a trailing comment.
    pub fn node_at_span(&self, span: Span) -> Option<NodeAtSpan<'_>> {
        let (document_index, document) = self
            .documents
            .iter()
            .enumerate()
            .find(|(_, document)| document.root.span.contains_span(span))?;
        let mut path = Vec::new();
        let has_alias = |node: &Node| {
            node.properties
                .anchor
                .as_ref()
                .and_then(|anchor| document.anchor_definition(anchor.definition))
                .is_some_and(|definition| definition.has_alias)
        };
        let mut node = &document.root;
        let mut inside_alias_target = has_alias(node);
        while let Some((segment, child)) = containing_child(node, span) {
            path.push(segment);
            node = child;
            inside_alias_target |= has_alias(node);
        }
        Some(NodeAtSpan {
            document_index,
            inside_alias_target,
            path,
            node,
        })
    }
}

/// The children of a collection stand in source order, so the first child that contains the span
/// is the first one that ends at or after it.
fn containing_child(node: &Node, span: Span) -> Option<(NodePathSegment<'_>, &Node)> {
    match &node.kind {
        NodeKind::Mapping(mapping) => {
            let around = positions_between(
                &mapping.entries,
                |entry| entry.key.span.end().max(entry.value.span.end()) < span.end(),
                |entry| entry.key.span.start().min(entry.value.span.start()) > span.start(),
            );
            let entry = mapping.entries.get(around)?.first()?;
            if entry.key.span.contains_span(span) {
                Some((NodePathSegment::KeyOfEntry { mapping, entry }, &entry.key))
            } else if entry.value.span.contains_span(span) {
                Some((
                    NodePathSegment::ValueOfEntry { mapping, entry },
                    &entry.value,
                ))
            } else {
                None
            }
        }
        NodeKind::Sequence(sequence) => {
            let item_index = positions_between(
                &sequence.items,
                |item| item.span.end() < span.end(),
                |item| item.span.start() > span.start(),
            )
            .next()?;
            let item = sequence.items.get(item_index)?;
            Some((
                NodePathSegment::SequenceItem {
                    sequence,
                    item_index,
                },
                item,
            ))
        }
        NodeKind::Scalar(_) | NodeKind::Alias(_) | NodeKind::Omitted(_) => None,
    }
}
