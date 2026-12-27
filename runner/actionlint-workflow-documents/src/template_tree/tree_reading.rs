use std::collections::HashMap;

use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::AliasNode;
use actionlint_yaml_syntax::AnchorDefinitionId;
use actionlint_yaml_syntax::MappingNode;
use actionlint_yaml_syntax::Node;
use actionlint_yaml_syntax::NodeKind;
use actionlint_yaml_syntax::ScalarNode;
use actionlint_yaml_syntax::SequenceNode;
use actionlint_yaml_syntax::YamlDocument;
use actionlint_yaml_syntax::measure_alias_expansion;

use crate::template_tree::scalar_reading::read_scalar;
use crate::template_tree::template_nodes::AliasUse;
use crate::template_tree::template_nodes::TemplateDocument;
use crate::template_tree::template_nodes::TemplateMapping;
use crate::template_tree::template_nodes::TemplateMappingEntry;
use crate::template_tree::template_nodes::TemplateNode;
use crate::template_tree::template_nodes::TemplateNodeKind;
use crate::template_tree::template_nodes::TemplateSequence;
use crate::template_tree::template_nodes::UnavailableReason;
use crate::template_tree::template_nodes::problem_span;
use crate::template_tree::template_problems::TemplateProblem;
use crate::template_tree::template_problems::TemplateProblemKind;
use crate::template_tree::template_scalar::TemplateScalar;

/// The runner counts every parsing event, including alias replays, and fails above 50000.
///
/// - [`YamlObjectReader.cs`, lines 420 to 425][event-limit]
///
/// [event-limit]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs#L420-L425
pub const RUNNER_YAML_EVENT_LIMIT: usize = 50_000;

const STREAM_AND_DOCUMENT_FRAMING_EVENTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodePosition {
    MappingKey,
    Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LimitState {
    WithinLimit,
    Exceeded,
}

/// The runner enters one depth level per sequence and mapping, and fails on the level past its
/// maximum depth. The maximum depth depends on the kind of file.
///
/// - One level per sequence and mapping: [`TemplateReader.cs`, lines 86 to 127][depth-levels]
/// - The failure: [`TemplateMemory.cs`, lines 354 to 358][depth-failure]
///
/// [depth-levels]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L86-L127
/// [depth-failure]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateMemory.cs#L354-L358
pub fn read_template_tree(
    document: &YamlDocument,
    nesting_depth_limit: usize,
) -> TemplateDocument<'_> {
    let mut anchored_nodes = HashMap::new();
    index_anchored_nodes(&document.root, &mut anchored_nodes);
    let mut reader = TreeReader {
        document,
        anchored_nodes,
        open_anchors: Vec::new(),
        event_count: STREAM_AND_DOCUMENT_FRAMING_EVENTS,
        event_limit: LimitState::WithinLimit,
        alias_written_in_the_document: None,
        first_alias_past_the_expansion_budget: measure_alias_expansion(document)
            .first_alias_past_the_budget,
        depth: 0,
        nesting_depth_limit,
        depth_limit: LimitState::WithinLimit,
        problems: Vec::new(),
    };
    let root = reader.read_node(&document.root, None, NodePosition::Value);
    TemplateDocument {
        yaml_document: document,
        root,
        problems: reader.problems,
        first_alias_past_the_expansion_budget: reader.first_alias_past_the_expansion_budget,
    }
}

fn index_anchored_nodes<'yaml>(
    node: &'yaml Node,
    index: &mut HashMap<AnchorDefinitionId, &'yaml Node>,
) {
    if let Some(anchor) = &node.properties.anchor {
        index.insert(anchor.definition, node);
    }
    match &node.kind {
        NodeKind::Sequence(sequence) => {
            for item in &sequence.items {
                index_anchored_nodes(item, index);
            }
        }
        NodeKind::Mapping(mapping) => {
            for entry in &mapping.entries {
                index_anchored_nodes(&entry.key, index);
                index_anchored_nodes(&entry.value, index);
            }
        }
        NodeKind::Scalar(_) | NodeKind::Alias(_) | NodeKind::Omitted(_) => {}
    }
}

struct TreeReader<'yaml> {
    document: &'yaml YamlDocument,
    anchored_nodes: HashMap<AnchorDefinitionId, &'yaml Node>,
    open_anchors: Vec<AnchorDefinitionId>,
    event_count: usize,
    event_limit: LimitState,
    alias_written_in_the_document: Option<&'yaml Node>,
    first_alias_past_the_expansion_budget: Option<Span>,
    depth: usize,
    nesting_depth_limit: usize,
    depth_limit: LimitState,
    problems: Vec<TemplateProblem>,
}

impl<'yaml> TreeReader<'yaml> {
    fn read_node(
        &mut self,
        node: &'yaml Node,
        alias_use: Option<AliasUse<'yaml>>,
        position: NodePosition,
    ) -> TemplateNode<'yaml> {
        let kind = match &node.kind {
            NodeKind::Alias(alias) => return self.read_alias(node, alias, position),
            NodeKind::Omitted(reason) => {
                TemplateNodeKind::Unavailable(UnavailableReason::OmittedByYamlParser(*reason))
            }
            NodeKind::Scalar(scalar) => self.read_scalar_node(node, scalar, alias_use, position),
            NodeKind::Sequence(sequence) => self.read_sequence(node, sequence, alias_use),
            NodeKind::Mapping(mapping) => self.read_mapping(node, mapping, alias_use),
        };
        TemplateNode {
            span: node.span,
            yaml: node,
            reached_through_alias: alias_use,
            kind,
        }
    }

    fn read_alias(
        &mut self,
        alias_node: &'yaml Node,
        alias: &AliasNode,
        position: NodePosition,
    ) -> TemplateNode<'yaml> {
        let unavailable = |reason| TemplateNode {
            span: alias_node.span,
            yaml: alias_node,
            reached_through_alias: None,
            kind: TemplateNodeKind::Unavailable(reason),
        };
        let Some((definition, anchor, target)) = alias.anchor_definition.and_then(|definition| {
            Some((
                definition,
                self.document.anchor_definition(definition)?,
                *self.anchored_nodes.get(&definition)?,
            ))
        }) else {
            return unavailable(UnavailableReason::UndefinedAlias);
        };
        if self.open_anchors.contains(&definition) {
            if let Err(reason) = self.admit_events(alias_node, None, 1) {
                return unavailable(reason);
            }
            self.problems.push(TemplateProblem {
                span: alias_node.span,
                kind: TemplateProblemKind::RecursiveAlias {
                    anchor_span: anchor.anchor_span,
                },
            });
            return unavailable(UnavailableReason::RecursiveAlias);
        }
        self.open_anchors.push(definition);
        let written_in_the_document = self.alias_written_in_the_document.is_none();
        if written_in_the_document {
            self.alias_written_in_the_document = Some(alias_node);
        }
        let node = self.read_node(
            target,
            Some(AliasUse {
                alias: alias_node,
                anchor,
            }),
            position,
        );
        if written_in_the_document {
            self.alias_written_in_the_document = None;
        }
        self.open_anchors.pop();
        node
    }

    fn read_scalar_node(
        &mut self,
        node: &'yaml Node,
        scalar: &'yaml ScalarNode,
        alias_use: Option<AliasUse<'yaml>>,
        position: NodePosition,
    ) -> TemplateNodeKind<'yaml> {
        if let Err(reason) = self.admit_events(node, alias_use, 1) {
            return TemplateNodeKind::Unavailable(reason);
        }
        if alias_use.is_some() && self.first_alias_past_the_expansion_budget.is_some() {
            return TemplateNodeKind::Unavailable(UnavailableReason::AliasExpansionBudgetExceeded);
        }
        let scalar = read_scalar(
            scalar,
            node.properties.tag.as_ref(),
            node.span,
            &mut self.problems,
        );
        if position == NodePosition::Value && matches!(scalar, TemplateScalar::InsertDirective(_)) {
            self.problems.push(TemplateProblem {
                span: problem_span(node.span, alias_use),
                kind: TemplateProblemKind::InsertDirectiveOutsideMappingKey,
            });
        }
        TemplateNodeKind::Scalar(scalar)
    }

    fn read_sequence(
        &mut self,
        node: &'yaml Node,
        sequence: &'yaml SequenceNode,
        alias_use: Option<AliasUse<'yaml>>,
    ) -> TemplateNodeKind<'yaml> {
        if let Err(reason) = self.enter_collection(node, alias_use) {
            return TemplateNodeKind::Unavailable(reason);
        }
        let items = sequence
            .items
            .iter()
            .map(|item| self.read_node(item, alias_use, NodePosition::Value))
            .collect();
        self.leave_collection(node);
        TemplateNodeKind::Sequence(TemplateSequence {
            style: sequence.style,
            items,
        })
    }

    fn read_mapping(
        &mut self,
        node: &'yaml Node,
        mapping: &'yaml MappingNode,
        alias_use: Option<AliasUse<'yaml>>,
    ) -> TemplateNodeKind<'yaml> {
        if let Err(reason) = self.enter_collection(node, alias_use) {
            return TemplateNodeKind::Unavailable(reason);
        }
        let mut entries = Vec::with_capacity(mapping.entries.len());
        for entry in &mapping.entries {
            let key = self.read_node(&entry.key, alias_use, NodePosition::MappingKey);
            if matches!(
                key.kind,
                TemplateNodeKind::Sequence(_) | TemplateNodeKind::Mapping(_)
            ) {
                self.problems.push(TemplateProblem {
                    span: key.problem_span(),
                    kind: TemplateProblemKind::NonScalarMappingKey,
                });
            }
            let value = self.read_node(&entry.value, alias_use, NodePosition::Value);
            entries.push(TemplateMappingEntry {
                key,
                key_origin: entry.key_origin,
                value,
            });
        }
        self.leave_collection(node);
        TemplateNodeKind::Mapping(TemplateMapping {
            style: mapping.style,
            entries,
        })
    }

    fn enter_collection(
        &mut self,
        node: &'yaml Node,
        alias_use: Option<AliasUse<'yaml>>,
    ) -> Result<(), UnavailableReason> {
        self.admit_events(node, alias_use, 2)?;
        if self.depth >= self.nesting_depth_limit {
            if self.depth_limit == LimitState::WithinLimit {
                self.depth_limit = LimitState::Exceeded;
                self.problems.push(TemplateProblem {
                    span: usage_span(node, alias_use),
                    kind: TemplateProblemKind::ExpandedNestingDepthLimitExceeded {
                        limit: self.nesting_depth_limit,
                    },
                });
            }
            return Err(UnavailableReason::ExpandedNestingDepthLimitExceeded);
        }
        self.depth += 1;
        if let Some(anchor) = &node.properties.anchor {
            self.open_anchors.push(anchor.definition);
        }
        Ok(())
    }

    fn leave_collection(&mut self, node: &'yaml Node) {
        self.depth -= 1;
        if node.properties.anchor.is_some() {
            self.open_anchors.pop();
        }
    }

    fn admit_events(
        &mut self,
        node: &'yaml Node,
        alias_use: Option<AliasUse<'yaml>>,
        events: usize,
    ) -> Result<(), UnavailableReason> {
        if self.event_limit == LimitState::Exceeded {
            return Err(UnavailableReason::RunnerYamlEventLimitExceeded);
        }
        self.event_count += events;
        if self.event_count > RUNNER_YAML_EVENT_LIMIT {
            self.event_limit = LimitState::Exceeded;
            self.problems.push(TemplateProblem {
                span: self
                    .alias_written_in_the_document
                    .map_or_else(|| usage_span(node, alias_use), |alias| alias.span),
                kind: TemplateProblemKind::RunnerYamlEventLimitExceeded {
                    limit: RUNNER_YAML_EVENT_LIMIT,
                },
            });
            return Err(UnavailableReason::RunnerYamlEventLimitExceeded);
        }
        Ok(())
    }
}

fn usage_span(node: &Node, alias_use: Option<AliasUse<'_>>) -> Span {
    alias_use.map_or(node.span, |alias_use| alias_use.alias.span)
}
