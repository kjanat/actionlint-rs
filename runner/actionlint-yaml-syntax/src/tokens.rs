use actionlint_diagnostics::source_text::Span;

use crate::scalar_source_map::ScalarSourceMap;
use crate::syntax_problems::YamlTokenCategory;
use crate::syntax_tree::DirectiveKind;
use crate::syntax_tree::ScalarStyle;
use crate::syntax_tree::TagNotation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScalarToken {
    pub(crate) style: ScalarStyle,
    pub(crate) value: String,
    pub(crate) source_map: ScalarSourceMap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TokenKind {
    StreamStart,
    StreamEnd,
    Directive(DirectiveKind),
    DocumentStart,
    DocumentEnd,
    BlockSequenceStart,
    BlockMappingStart,
    BlockEnd,
    FlowSequenceStart,
    FlowSequenceEnd,
    FlowMappingStart,
    FlowMappingEnd,
    BlockEntry,
    FlowEntry,
    Key { explicit: bool },
    Value,
    Alias(String),
    Anchor(String),
    Tag(TagNotation),
    Scalar(ScalarToken),
}

impl TokenKind {
    pub(crate) fn category(&self) -> YamlTokenCategory {
        match self {
            Self::StreamStart => YamlTokenCategory::StreamStart,
            Self::StreamEnd => YamlTokenCategory::StreamEnd,
            Self::Directive(_) => YamlTokenCategory::Directive,
            Self::DocumentStart => YamlTokenCategory::DocumentStart,
            Self::DocumentEnd => YamlTokenCategory::DocumentEnd,
            Self::BlockSequenceStart => YamlTokenCategory::BlockSequenceStart,
            Self::BlockMappingStart => YamlTokenCategory::BlockMappingStart,
            Self::BlockEnd => YamlTokenCategory::BlockEnd,
            Self::FlowSequenceStart => YamlTokenCategory::FlowSequenceStart,
            Self::FlowSequenceEnd => YamlTokenCategory::FlowSequenceEnd,
            Self::FlowMappingStart => YamlTokenCategory::FlowMappingStart,
            Self::FlowMappingEnd => YamlTokenCategory::FlowMappingEnd,
            Self::BlockEntry => YamlTokenCategory::BlockEntry,
            Self::FlowEntry => YamlTokenCategory::FlowEntry,
            Self::Key { .. } => YamlTokenCategory::Key,
            Self::Value => YamlTokenCategory::Value,
            Self::Alias(_) => YamlTokenCategory::Alias,
            Self::Anchor(_) => YamlTokenCategory::Anchor,
            Self::Tag(_) => YamlTokenCategory::Tag,
            Self::Scalar(_) => YamlTokenCategory::Scalar,
        }
    }

    pub(crate) fn starts_node(&self) -> bool {
        matches!(
            self,
            Self::Alias(_)
                | Self::Anchor(_)
                | Self::Tag(_)
                | Self::Scalar(_)
                | Self::BlockSequenceStart
                | Self::BlockMappingStart
                | Self::FlowSequenceStart
                | Self::FlowMappingStart
        )
    }

    pub(crate) fn ends_document(&self) -> bool {
        matches!(
            self,
            Self::StreamEnd | Self::Directive(_) | Self::DocumentStart | Self::DocumentEnd
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) span: Span,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::positions::empty_span_at;
    use crate::syntax_tree::DirectiveKind;
    use crate::syntax_tree::ScalarStyle;

    #[test]
    fn every_token_kind_has_a_category() {
        let scalar = ScalarToken {
            style: ScalarStyle::Plain,
            value: String::new(),
            source_map: ScalarSourceMap::empty_at(empty_span_at(0).start()),
        };
        let categories: Vec<_> = [
            TokenKind::StreamStart,
            TokenKind::StreamEnd,
            TokenKind::Directive(DirectiveKind::Reserved {
                name: "X".to_owned(),
            }),
            TokenKind::DocumentStart,
            TokenKind::DocumentEnd,
            TokenKind::BlockSequenceStart,
            TokenKind::BlockMappingStart,
            TokenKind::BlockEnd,
            TokenKind::FlowSequenceStart,
            TokenKind::FlowSequenceEnd,
            TokenKind::FlowMappingStart,
            TokenKind::FlowMappingEnd,
            TokenKind::BlockEntry,
            TokenKind::FlowEntry,
            TokenKind::Key { explicit: false },
            TokenKind::Value,
            TokenKind::Alias("a".to_owned()),
            TokenKind::Anchor("a".to_owned()),
            TokenKind::Tag(TagNotation::NonSpecific),
            TokenKind::Scalar(scalar),
        ]
        .iter()
        .map(TokenKind::category)
        .collect();
        similar_asserts::assert_eq!(
            actual: categories,
            expected: [
                YamlTokenCategory::StreamStart,
                YamlTokenCategory::StreamEnd,
                YamlTokenCategory::Directive,
                YamlTokenCategory::DocumentStart,
                YamlTokenCategory::DocumentEnd,
                YamlTokenCategory::BlockSequenceStart,
                YamlTokenCategory::BlockMappingStart,
                YamlTokenCategory::BlockEnd,
                YamlTokenCategory::FlowSequenceStart,
                YamlTokenCategory::FlowSequenceEnd,
                YamlTokenCategory::FlowMappingStart,
                YamlTokenCategory::FlowMappingEnd,
                YamlTokenCategory::BlockEntry,
                YamlTokenCategory::FlowEntry,
                YamlTokenCategory::Key,
                YamlTokenCategory::Value,
                YamlTokenCategory::Alias,
                YamlTokenCategory::Anchor,
                YamlTokenCategory::Tag,
                YamlTokenCategory::Scalar,
            ]
        );
    }
}
