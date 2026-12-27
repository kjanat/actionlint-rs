use actionlint_diagnostics::source_text::Span;

use crate::syntax_tree::AliasNode;
use crate::syntax_tree::Node;
use crate::syntax_tree::NodeKind;
use crate::syntax_tree::YamlDocument;

/// A reader that replaces each alias by its anchored node stops when the aliases of one document
/// add more nodes than this, or more source bytes than
/// [`MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES`].
pub const MAXIMUM_NODES_ADDED_BY_ALIASES: usize = 10_000;

pub const MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES: usize = 300_000;

/// What the aliases of a document add when each one is replaced by its anchored node.
///
/// Both sums saturate. An alias inside its own anchored node adds `usize::MAX` to both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AliasExpansion {
    pub added_nodes: usize,
    pub added_source_bytes: usize,
    /// The first alias, in document order, at which a sum passes its maximum.
    pub first_alias_past_the_budget: Option<Span>,
}

pub fn measure_alias_expansion(document: &YamlDocument) -> AliasExpansion {
    let mut measurement = Measurement {
        anchored_nodes: vec![None; document.anchor_definitions.len()],
        expansion: AliasExpansion {
            added_nodes: 0,
            added_source_bytes: 0,
            first_alias_past_the_budget: None,
        },
    };
    measurement.measure(&document.root);
    measurement.expansion
}

struct Measurement {
    /// The nodes and the source bytes of each anchored node that the measurement has reached,
    /// with the aliases inside it replaced.
    anchored_nodes: Vec<Option<(usize, usize)>>,
    expansion: AliasExpansion,
}

impl Measurement {
    /// Gives the nodes of `node` with its aliases replaced, and the source bytes that those
    /// aliases add.
    fn measure(&mut self, node: &Node) -> (usize, usize) {
        let anchor = node.properties.anchor.as_ref();
        let anchor = anchor.map(|anchor| anchor.definition.0);
        if let Some(open) = anchor.and_then(|anchor| self.anchored_nodes.get_mut(anchor)) {
            *open = Some((usize::MAX, usize::MAX));
        }
        let (nodes, added_source_bytes) = match &node.kind {
            NodeKind::Alias(alias) => self.add_anchored_node_of(alias, node.span),
            NodeKind::Scalar(_) | NodeKind::Omitted(_) => (0, 0),
            NodeKind::Sequence(sequence) => self.measure_each(sequence.items.iter()),
            NodeKind::Mapping(mapping) => {
                let entries = mapping.entries.iter();
                self.measure_each(entries.flat_map(|entry| [&entry.key, &entry.value]))
            }
        };
        let nodes = nodes.saturating_add(1);
        if let Some(measured) = anchor.and_then(|anchor| self.anchored_nodes.get_mut(anchor)) {
            let written = node.span.end().to_usize() - node.span.start().to_usize();
            *measured = Some((nodes, written.saturating_add(added_source_bytes)));
        }
        (nodes, added_source_bytes)
    }

    fn measure_each<'yaml>(&mut self, nodes: impl Iterator<Item = &'yaml Node>) -> (usize, usize) {
        nodes.fold((0, 0), |(nodes, source_bytes): (usize, usize), node| {
            let (more_nodes, more_source_bytes) = self.measure(node);
            (
                nodes.saturating_add(more_nodes),
                source_bytes.saturating_add(more_source_bytes),
            )
        })
    }

    fn add_anchored_node_of(&mut self, alias: &AliasNode, alias_span: Span) -> (usize, usize) {
        let anchored_node = alias
            .anchor_definition
            .and_then(|definition| *self.anchored_nodes.get(definition.0)?);
        let Some((nodes, source_bytes)) = anchored_node else {
            return (0, 0);
        };
        let expansion = &mut self.expansion;
        expansion.added_nodes = expansion.added_nodes.saturating_add(nodes);
        expansion.added_source_bytes = expansion.added_source_bytes.saturating_add(source_bytes);
        if expansion.first_alias_past_the_budget.is_none()
            && (expansion.added_nodes > MAXIMUM_NODES_ADDED_BY_ALIASES
                || expansion.added_source_bytes > MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES)
        {
            expansion.first_alias_past_the_budget = Some(alias_span);
        }
        (nodes, source_bytes)
    }
}
