use actionlint_source_text::Span;

use crate::comments::Comment;
use crate::scalar_source_map::ScalarSourceMap;
use crate::syntax_problems::YamlSyntaxProblem;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlStream {
    pub byte_order_mark: Option<Span>,
    pub documents: Vec<YamlDocument>,
    pub comments: Vec<Comment>,
    pub syntax_problems: Vec<YamlSyntaxProblem>,
    pub reasons_for_incompleteness: Vec<OmissionReason>,
}

impl YamlStream {
    pub fn comment_on_line(&self, one_based_line: u32) -> Option<&Comment> {
        let index = self
            .comments
            .partition_point(|comment| comment.one_based_line < one_based_line);
        self.comments
            .get(index)
            .filter(|comment| comment.one_based_line == one_based_line)
    }

    pub fn comments_within(&self, span: Span) -> impl Iterator<Item = &Comment> {
        self.comments
            .iter()
            .filter(move |comment| span.contains_span(comment.span))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlDocument {
    pub span: Span,
    pub directives: Vec<Directive>,
    pub start_marker: Option<Span>,
    pub root: Node,
    pub end_marker: Option<Span>,
    pub anchor_definitions: Vec<AnchorDefinition>,
}

impl YamlDocument {
    pub fn anchor_definition(&self, identifier: AnchorDefinitionId) -> Option<&AnchorDefinition> {
        self.anchor_definitions.get(identifier.0)
    }

    pub fn alias_target(&self, alias: &AliasNode) -> Option<&AnchorDefinition> {
        alias
            .anchor_definition
            .and_then(|identifier| self.anchor_definition(identifier))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    pub span: Span,
    pub kind: DirectiveKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectiveKind {
    YamlVersion { major: u32, minor: u32 },
    TagHandle { handle: String, prefix: String },
    Reserved { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AnchorDefinitionId(pub(crate) usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorDefinition {
    pub name: String,
    pub anchor_span: Span,
    pub node_span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub span: Span,
    pub properties: NodeProperties,
    pub kind: NodeKind,
}

impl Node {
    pub fn as_scalar(&self) -> Option<&ScalarNode> {
        match &self.kind {
            NodeKind::Scalar(scalar) => Some(scalar),
            NodeKind::Sequence(_)
            | NodeKind::Mapping(_)
            | NodeKind::Alias(_)
            | NodeKind::Omitted(_) => None,
        }
    }

    pub fn as_sequence(&self) -> Option<&SequenceNode> {
        match &self.kind {
            NodeKind::Sequence(sequence) => Some(sequence),
            NodeKind::Scalar(_)
            | NodeKind::Mapping(_)
            | NodeKind::Alias(_)
            | NodeKind::Omitted(_) => None,
        }
    }

    pub fn as_mapping(&self) -> Option<&MappingNode> {
        match &self.kind {
            NodeKind::Mapping(mapping) => Some(mapping),
            NodeKind::Scalar(_)
            | NodeKind::Sequence(_)
            | NodeKind::Alias(_)
            | NodeKind::Omitted(_) => None,
        }
    }

    pub fn as_alias(&self) -> Option<&AliasNode> {
        match &self.kind {
            NodeKind::Alias(alias) => Some(alias),
            NodeKind::Scalar(_)
            | NodeKind::Sequence(_)
            | NodeKind::Mapping(_)
            | NodeKind::Omitted(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NodeProperties {
    pub anchor: Option<Anchor>,
    pub tag: Option<Tag>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub name: String,
    pub span: Span,
    pub definition: AnchorDefinitionId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub span: Span,
    pub notation: TagNotation,
    pub resolved: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagNotation {
    Verbatim { uri: String },
    Shorthand { handle: String, suffix: String },
    NonSpecific,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Scalar(ScalarNode),
    Sequence(SequenceNode),
    Mapping(MappingNode),
    Alias(AliasNode),
    Omitted(OmissionReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OmissionReason {
    NestingDepthLimitExceeded,
    NodeCountLimitExceeded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScalarNode {
    pub style: ScalarStyle,
    pub content_span: Span,
    pub value: String,
    pub source_map: ScalarSourceMap,
}

impl ScalarNode {
    pub fn is_empty_node(&self) -> bool {
        self.style == ScalarStyle::Plain && self.content_span.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarStyle {
    Plain,
    SingleQuoted,
    DoubleQuoted,
    Literal(BlockScalarHeader),
    Folded(BlockScalarHeader),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockScalarHeader {
    pub chomping: BlockScalarChompingIndicator,
    pub explicit_indentation_indicator: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockScalarChompingIndicator {
    Strip,
    Clip,
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionStyle {
    Block,
    Flow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceNode {
    pub style: CollectionStyle,
    pub items: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingNode {
    pub style: CollectionStyle,
    pub entries: Vec<MappingEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingEntry {
    pub explicit_key_indicator: Option<Span>,
    pub key: Node,
    pub key_origin: MappingKeyOrigin,
    pub value_indicator: Option<Span>,
    pub value: Node,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingKeyOrigin {
    WrittenInTheSource,
    SuppliedByErrorRecovery,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasNode {
    pub name: String,
    pub anchor_definition: Option<AnchorDefinitionId>,
}
