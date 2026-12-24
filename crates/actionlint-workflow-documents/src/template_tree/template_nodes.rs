use actionlint_source_text::Span;
use actionlint_yaml_syntax::{
    Anchor, AnchorDefinition, CollectionStyle, MappingKeyOrigin, Node, OmissionReason, Tag,
    YamlDocument,
};

use crate::template_tree::template_problems::TemplateProblem;
use crate::template_tree::template_scalar::{
    ExpressionStringLiteral, InsertDirective, InterpolatedString, LiteralScalar,
    TemplateExpression, TemplateScalar,
};

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateDocument<'yaml> {
    pub yaml_document: &'yaml YamlDocument,
    pub root: TemplateNode<'yaml>,
    pub problems: Vec<TemplateProblem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateNode<'yaml> {
    pub span: Span,
    pub yaml: &'yaml Node,
    pub reached_through_alias: Option<AliasUse<'yaml>>,
    pub kind: TemplateNodeKind<'yaml>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AliasUse<'yaml> {
    pub alias: &'yaml Node,
    pub anchor: &'yaml AnchorDefinition,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TemplateNodeKind<'yaml> {
    Scalar(TemplateScalar<'yaml>),
    Sequence(TemplateSequence<'yaml>),
    Mapping(TemplateMapping<'yaml>),
    Unavailable(UnavailableReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnavailableReason {
    OmittedByYamlParser(OmissionReason),
    UndefinedAlias,
    RecursiveAlias,
    RunnerYamlEventLimitExceeded,
    ExpandedNestingDepthLimitExceeded,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateSequence<'yaml> {
    pub style: CollectionStyle,
    pub items: Vec<TemplateNode<'yaml>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateMapping<'yaml> {
    pub style: CollectionStyle,
    pub entries: Vec<TemplateMappingEntry<'yaml>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateMappingEntry<'yaml> {
    pub key: TemplateNode<'yaml>,
    pub key_origin: MappingKeyOrigin,
    pub value: TemplateNode<'yaml>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MappingKey<'tree, 'yaml> {
    Literal(&'tree LiteralScalar<'yaml>),
    ExpressionStringLiteral(&'tree ExpressionStringLiteral<'yaml>),
    InsertDirective(&'tree InsertDirective),
    Expression(ExpressionMappingKey<'tree, 'yaml>),
    NonScalar(&'tree TemplateNode<'yaml>),
    Unavailable(&'tree TemplateNode<'yaml>, UnavailableReason),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ExpressionMappingKey<'tree, 'yaml> {
    SingleExpression(&'tree TemplateExpression<'yaml>),
    Interpolated(&'tree InterpolatedString<'yaml>),
}

impl<'tree> MappingKey<'tree, '_> {
    pub fn text(self) -> Option<&'tree str> {
        match self {
            Self::Literal(literal) => Some(literal.value),
            Self::ExpressionStringLiteral(literal) => Some(&literal.value),
            Self::InsertDirective(_)
            | Self::Expression(_)
            | Self::NonScalar(_)
            | Self::Unavailable(..) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyComparison {
    Exact,
    AsciiCaseInsensitive,
}

impl KeyComparison {
    pub fn matches(self, written: &str, wanted: &str) -> bool {
        match self {
            Self::Exact => written == wanted,
            Self::AsciiCaseInsensitive => written.eq_ignore_ascii_case(wanted),
        }
    }
}

impl<'yaml> TemplateNode<'yaml> {
    pub fn usage_span(&self) -> Span {
        self.reached_through_alias
            .map_or(self.span, |alias_use| alias_use.alias.span)
    }

    pub fn problem_span(&self) -> Span {
        problem_span(self.span, self.reached_through_alias)
    }

    pub fn anchor(&self) -> Option<&'yaml Anchor> {
        self.yaml.properties.anchor.as_ref()
    }

    pub fn tag(&self) -> Option<&'yaml Tag> {
        self.yaml.properties.tag.as_ref()
    }

    pub fn as_scalar(&self) -> Option<&TemplateScalar<'yaml>> {
        match &self.kind {
            TemplateNodeKind::Scalar(scalar) => Some(scalar),
            TemplateNodeKind::Sequence(_)
            | TemplateNodeKind::Mapping(_)
            | TemplateNodeKind::Unavailable(_) => None,
        }
    }

    pub fn as_sequence(&self) -> Option<&TemplateSequence<'yaml>> {
        match &self.kind {
            TemplateNodeKind::Sequence(sequence) => Some(sequence),
            TemplateNodeKind::Scalar(_)
            | TemplateNodeKind::Mapping(_)
            | TemplateNodeKind::Unavailable(_) => None,
        }
    }

    pub fn as_mapping(&self) -> Option<&TemplateMapping<'yaml>> {
        match &self.kind {
            TemplateNodeKind::Mapping(mapping) => Some(mapping),
            TemplateNodeKind::Scalar(_)
            | TemplateNodeKind::Sequence(_)
            | TemplateNodeKind::Unavailable(_) => None,
        }
    }

    pub fn single_expression(&self) -> Option<&TemplateExpression<'yaml>> {
        match self.as_scalar()? {
            TemplateScalar::SingleExpression(expression) => Some(expression),
            TemplateScalar::Literal(_)
            | TemplateScalar::ExpressionStringLiteral(_)
            | TemplateScalar::InsertDirective(_)
            | TemplateScalar::Interpolated(_) => None,
        }
    }

    pub fn is_single_expression(&self) -> bool {
        self.single_expression().is_some()
    }

    pub fn expressions(&self) -> SubtreeExpressions<'_, 'yaml> {
        SubtreeExpressions {
            pending_nodes: vec![self],
            pending_expressions: Vec::new(),
        }
    }
}

impl<'yaml> TemplateMappingEntry<'yaml> {
    pub fn key_kind(&self) -> MappingKey<'_, 'yaml> {
        match &self.key.kind {
            TemplateNodeKind::Scalar(TemplateScalar::Literal(literal)) => {
                MappingKey::Literal(literal)
            }
            TemplateNodeKind::Scalar(TemplateScalar::ExpressionStringLiteral(literal)) => {
                MappingKey::ExpressionStringLiteral(literal)
            }
            TemplateNodeKind::Scalar(TemplateScalar::InsertDirective(directive)) => {
                MappingKey::InsertDirective(directive)
            }
            TemplateNodeKind::Scalar(TemplateScalar::SingleExpression(expression)) => {
                MappingKey::Expression(ExpressionMappingKey::SingleExpression(expression))
            }
            TemplateNodeKind::Scalar(TemplateScalar::Interpolated(interpolated)) => {
                MappingKey::Expression(ExpressionMappingKey::Interpolated(interpolated))
            }
            TemplateNodeKind::Sequence(_) | TemplateNodeKind::Mapping(_) => {
                MappingKey::NonScalar(&self.key)
            }
            TemplateNodeKind::Unavailable(reason) => MappingKey::Unavailable(&self.key, *reason),
        }
    }
}

impl<'yaml> TemplateMapping<'yaml> {
    pub fn entries_with_text_keys(
        &self,
    ) -> impl Iterator<Item = (&str, &TemplateMappingEntry<'yaml>)> {
        self.entries
            .iter()
            .filter_map(|entry| entry.key_kind().text().map(|text| (text, entry)))
    }

    pub fn entries_with_key<'mapping>(
        &'mapping self,
        key: &str,
        comparison: KeyComparison,
    ) -> impl Iterator<Item = &'mapping TemplateMappingEntry<'yaml>> {
        self.entries_with_text_keys()
            .filter(move |(text, _)| comparison.matches(text, key))
            .map(|(_, entry)| entry)
    }

    pub fn first_entry_with_key(
        &self,
        key: &str,
        comparison: KeyComparison,
    ) -> Option<&TemplateMappingEntry<'yaml>> {
        self.entries_with_key(key, comparison).next()
    }

    pub fn insert_directive_entries(&self) -> impl Iterator<Item = &TemplateMappingEntry<'yaml>> {
        self.entries
            .iter()
            .filter(|entry| matches!(entry.key_kind(), MappingKey::InsertDirective(_)))
    }
}

pub struct SubtreeExpressions<'tree, 'yaml> {
    pending_nodes: Vec<&'tree TemplateNode<'yaml>>,
    pending_expressions: Vec<&'tree TemplateExpression<'yaml>>,
}

impl<'tree, 'yaml> Iterator for SubtreeExpressions<'tree, 'yaml> {
    type Item = &'tree TemplateExpression<'yaml>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(expression) = self.pending_expressions.pop() {
                return Some(expression);
            }
            let node = self.pending_nodes.pop()?;
            match &node.kind {
                TemplateNodeKind::Scalar(scalar) => {
                    self.pending_expressions
                        .extend(scalar.expressions().into_iter().rev());
                }
                TemplateNodeKind::Sequence(sequence) => {
                    self.pending_nodes.extend(sequence.items.iter().rev());
                }
                TemplateNodeKind::Mapping(mapping) => {
                    self.pending_nodes.extend(
                        mapping
                            .entries
                            .iter()
                            .rev()
                            .flat_map(|entry| [&entry.value, &entry.key]),
                    );
                }
                TemplateNodeKind::Unavailable(_) => {}
            }
        }
    }
}

pub(crate) fn problem_span(node_span: Span, alias_use: Option<AliasUse<'_>>) -> Span {
    match alias_use {
        Some(alias_use) if alias_use.anchor.node_span == node_span => alias_use.alias.span,
        Some(_) | None => node_span,
    }
}
