use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::Anchor;
use actionlint_yaml_syntax::Tag;

use crate::template_tree::template_nodes::KeyComparison;
use crate::template_tree::template_nodes::MappingKey;
use crate::template_tree::template_nodes::TemplateMapping;
use crate::template_tree::template_nodes::TemplateMappingEntry;
use crate::template_tree::template_nodes::TemplateNode;
use crate::template_tree::template_nodes::TemplateNodeKind;
use crate::template_tree::template_scalar::InterpolatedString;
use crate::template_tree::template_scalar::InterpolationSegment;
use crate::template_tree::template_scalar::TemplateExpression;
use crate::template_tree::template_scalar::TemplateScalar;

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

impl<'yaml> TemplateNode<'yaml> {
    pub fn usage_span(&self) -> Span {
        self.reached_through_alias
            .map_or(self.span, |alias_use| alias_use.alias.span)
    }

    pub fn anchor(&self) -> Option<&'yaml Anchor> {
        self.yaml.properties.anchor.as_ref()
    }

    pub fn tag(&self) -> Option<&'yaml Tag> {
        self.yaml.properties.tag.as_ref()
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

impl<'yaml> TemplateScalar<'yaml> {
    pub fn expressions(&self) -> Vec<&TemplateExpression<'yaml>> {
        match self {
            Self::Literal(_) | Self::InsertDirective(_) => Vec::new(),
            Self::SingleExpression(expression) => vec![expression],
            Self::ExpressionStringLiteral(literal) => vec![&literal.expression],
            Self::Interpolated(interpolated) => interpolated.expressions().collect(),
        }
    }
}

impl<'yaml> InterpolatedString<'yaml> {
    pub fn expressions(&self) -> impl Iterator<Item = &TemplateExpression<'yaml>> {
        self.segments.iter().filter_map(|segment| match segment {
            InterpolationSegment::Text(_) => None,
            InterpolationSegment::Expression(expression) => Some(expression),
        })
    }
}

impl TemplateExpression<'_> {
    pub fn source_span_of(&self, span_in_expression: Span) -> Option<Span> {
        let start = span_in_expression.start().to_usize();
        let end = span_in_expression.end().to_usize();
        if end > self.inner_text.len() {
            return None;
        }
        let inner_start = self.inner_decoded_range().start;
        self.scalar_source_map()
            .source_span_of_decoded_range(inner_start + start..inner_start + end)
    }
}
