use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::AnchorDefinition;
use actionlint_yaml_syntax::CollectionStyle;
use actionlint_yaml_syntax::MappingKeyOrigin;
use actionlint_yaml_syntax::Node;
use actionlint_yaml_syntax::OmissionReason;
use actionlint_yaml_syntax::YamlDocument;

use crate::template_tree::template_problems::TemplateProblem;
use crate::template_tree::template_scalar::ExpressionStringLiteral;
use crate::template_tree::template_scalar::InsertDirective;
use crate::template_tree::template_scalar::InterpolatedString;
use crate::template_tree::template_scalar::LiteralScalar;
use crate::template_tree::template_scalar::TemplateExpression;
use crate::template_tree::template_scalar::TemplateScalar;

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateDocument<'yaml> {
    pub yaml_document: &'yaml YamlDocument,
    pub root: TemplateNode<'yaml>,
    pub problems: Vec<TemplateProblem>,
    /// The reader follows the aliases of such a document to count the YAML events of the runner,
    /// and reads no scalar that it reaches through an alias.
    pub first_alias_past_the_expansion_budget: Option<Span>,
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
    AliasExpansionBudgetExceeded,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyComparison {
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

    /// A text that two keys share exactly when they match.
    pub fn text_shared_by_matching_keys(self, key: &str) -> String {
        match self {
            Self::Exact => key.to_owned(),
            Self::AsciiCaseInsensitive => key.to_ascii_lowercase(),
        }
    }
}

impl<'yaml> TemplateNode<'yaml> {
    pub fn text_span(&self) -> Option<Span> {
        self.yaml
            .as_scalar()
            .and_then(|scalar| scalar.source_map.verbatim_source_span())
    }

    pub fn problem_span(&self) -> Span {
        problem_span(self.span, self.reached_through_alias)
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

pub(crate) fn problem_span(node_span: Span, alias_use: Option<AliasUse<'_>>) -> Span {
    match alias_use {
        Some(alias_use) if alias_use.anchor.node_span == node_span => alias_use.alias.span,
        Some(_) | None => node_span,
    }
}
