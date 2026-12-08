use actionlint_diagnostic::{Diagnostic, DiagnosticCode, Location, RuleId, Severity};
use actionlint_source_text::SourceId;

use crate::syntax_problems::{
    NodePropertyKind, YamlSyntaxProblem, YamlSyntaxProblemKind, YamlTokenCategory,
};
use crate::syntax_tree::OmissionReason;

pub(crate) fn syntax_diagnostic(
    problem: &YamlSyntaxProblem,
    source: SourceId,
) -> Option<Diagnostic> {
    let rule = RuleId::new("syntax-check").ok();
    let code = DiagnosticCode::new(code(&problem.kind)).ok();
    rule.zip(code).map(|(rule, code)| {
        Diagnostic::new(
            rule,
            code,
            severity(&problem.kind),
            Location {
                source,
                span: problem.span,
            },
            message(&problem.kind),
        )
    })
}

pub(crate) fn incompleteness_reason(reason: OmissionReason) -> &'static str {
    match reason {
        OmissionReason::NestingDepthLimitExceeded => {
            "the YAML stream nests deeper than the nesting depth limit"
        }
        OmissionReason::NodeCountLimitExceeded => {
            "the YAML stream has more nodes than the node count limit"
        }
    }
}

fn code(kind: &YamlSyntaxProblemKind) -> &'static str {
    match kind {
        YamlSyntaxProblemKind::UnterminatedQuotedScalar => "unterminated-quoted-scalar",
        YamlSyntaxProblemKind::InvalidEscape { .. } => "invalid-escape",
        YamlSyntaxProblemKind::TabInIndentation => "tab-in-indentation",
        YamlSyntaxProblemKind::UnexpectedCharacter { .. } => "unexpected-character",
        YamlSyntaxProblemKind::MappingValueNotAllowed => "mapping-value-not-allowed",
        YamlSyntaxProblemKind::MappingKeyNotAllowed => "mapping-key-not-allowed",
        YamlSyntaxProblemKind::SequenceEntryNotAllowed => "sequence-entry-not-allowed",
        YamlSyntaxProblemKind::UnterminatedFlowCollection => "unterminated-flow-collection",
        YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { .. } => "unmatched-flow-collection-end",
        YamlSyntaxProblemKind::MismatchedFlowCollectionEnd { .. } => {
            "mismatched-flow-collection-end"
        }
        YamlSyntaxProblemKind::InvalidBlockScalarHeader => "invalid-block-scalar-header",
        YamlSyntaxProblemKind::InvalidDirective => "invalid-directive",
        YamlSyntaxProblemKind::EmptyAnchorName => "empty-anchor-name",
        YamlSyntaxProblemKind::EmptyAliasName => "empty-alias-name",
        YamlSyntaxProblemKind::InvalidTag => "invalid-tag",
        YamlSyntaxProblemKind::UnterminatedVerbatimTag => "unterminated-verbatim-tag",
        YamlSyntaxProblemKind::BadIndentation => "bad-indentation",
        YamlSyntaxProblemKind::MissingMappingValueIndicator => "missing-mapping-value-indicator",
        YamlSyntaxProblemKind::MissingSequenceEntryIndicator => "missing-sequence-entry-indicator",
        YamlSyntaxProblemKind::MissingFlowEntrySeparator => "missing-flow-entry-separator",
        YamlSyntaxProblemKind::UnexpectedToken { .. } => "unexpected-token",
        YamlSyntaxProblemKind::ContentAfterDocumentRoot => "content-after-document-root",
        YamlSyntaxProblemKind::UndefinedAlias { .. } => "undefined-alias",
        YamlSyntaxProblemKind::DuplicateAnchor { .. } => "duplicate-anchor",
        YamlSyntaxProblemKind::UnusedAnchor { .. } => "unused-anchor",
        YamlSyntaxProblemKind::AliasWithProperties => "alias-with-properties",
        YamlSyntaxProblemKind::DuplicateNodeProperty { .. } => "duplicate-node-property",
        YamlSyntaxProblemKind::DuplicateYamlDirective => "duplicate-yaml-directive",
        YamlSyntaxProblemKind::UnsupportedYamlVersion { .. } => "unsupported-yaml-version",
        YamlSyntaxProblemKind::DirectiveWithoutDocumentStart => "directive-without-document-start",
        YamlSyntaxProblemKind::UndefinedTagHandle { .. } => "undefined-tag-handle",
        YamlSyntaxProblemKind::DuplicateTagDirective { .. } => "duplicate-tag-directive",
        YamlSyntaxProblemKind::NestingDepthLimitExceeded { .. } => "nesting-depth-limit-exceeded",
        YamlSyntaxProblemKind::NodeCountLimitExceeded { .. } => "node-count-limit-exceeded",
    }
}

fn severity(kind: &YamlSyntaxProblemKind) -> Severity {
    match kind {
        YamlSyntaxProblemKind::UnusedAnchor { .. } => Severity::Information,
        YamlSyntaxProblemKind::DuplicateAnchor { .. } => Severity::Warning,
        _ => Severity::Error,
    }
}

fn code_point(character: char) -> String {
    format!("U+{:04X}", u32::from(character))
}

fn token_category(category: YamlTokenCategory) -> &'static str {
    match category {
        YamlTokenCategory::StreamStart => "start of stream",
        YamlTokenCategory::StreamEnd => "end of stream",
        YamlTokenCategory::Directive => "directive",
        YamlTokenCategory::DocumentStart => "document start marker",
        YamlTokenCategory::DocumentEnd => "document end marker",
        YamlTokenCategory::BlockSequenceStart => "block sequence",
        YamlTokenCategory::BlockMappingStart => "block mapping",
        YamlTokenCategory::BlockEnd => "end of block collection",
        YamlTokenCategory::FlowSequenceStart => "flow sequence start",
        YamlTokenCategory::FlowSequenceEnd => "flow sequence end",
        YamlTokenCategory::FlowMappingStart => "flow mapping start",
        YamlTokenCategory::FlowMappingEnd => "flow mapping end",
        YamlTokenCategory::BlockEntry => "sequence entry indicator",
        YamlTokenCategory::FlowEntry => "flow entry separator",
        YamlTokenCategory::Key => "mapping key",
        YamlTokenCategory::Value => "mapping value indicator",
        YamlTokenCategory::Alias => "alias",
        YamlTokenCategory::Anchor => "anchor",
        YamlTokenCategory::Tag => "tag",
        YamlTokenCategory::Scalar => "scalar",
    }
}

fn message(kind: &YamlSyntaxProblemKind) -> String {
    match kind {
        YamlSyntaxProblemKind::UnterminatedQuotedScalar => {
            "quoted scalar has no closing quote".to_owned()
        }
        YamlSyntaxProblemKind::InvalidEscape { sequence } => {
            format!("escape sequence {sequence} is invalid in a double-quoted scalar")
        }
        YamlSyntaxProblemKind::TabInIndentation => "indentation contains U+0009".to_owned(),
        YamlSyntaxProblemKind::UnexpectedCharacter { character } => {
            format!("{} cannot start a token here", code_point(*character))
        }
        YamlSyntaxProblemKind::MappingValueNotAllowed => {
            "mapping value is not allowed here".to_owned()
        }
        YamlSyntaxProblemKind::MappingKeyNotAllowed => {
            "explicit mapping key is not allowed here".to_owned()
        }
        YamlSyntaxProblemKind::SequenceEntryNotAllowed => {
            "sequence entry is not allowed here".to_owned()
        }
        YamlSyntaxProblemKind::UnterminatedFlowCollection => {
            "flow collection is never closed".to_owned()
        }
        YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character } => {
            format!("{} closes no flow collection", code_point(*character))
        }
        YamlSyntaxProblemKind::MismatchedFlowCollectionEnd { expected, found } => format!(
            "{} closes a flow collection that {} should close",
            code_point(*found),
            code_point(*expected)
        ),
        YamlSyntaxProblemKind::InvalidBlockScalarHeader => {
            "block scalar header is invalid".to_owned()
        }
        YamlSyntaxProblemKind::InvalidDirective => "directive is invalid".to_owned(),
        YamlSyntaxProblemKind::EmptyAnchorName => "anchor has no name".to_owned(),
        YamlSyntaxProblemKind::EmptyAliasName => "alias has no name".to_owned(),
        YamlSyntaxProblemKind::InvalidTag => "tag is invalid".to_owned(),
        YamlSyntaxProblemKind::UnterminatedVerbatimTag => {
            "verbatim tag has no closing U+003E".to_owned()
        }
        YamlSyntaxProblemKind::BadIndentation => "content is indented inconsistently".to_owned(),
        YamlSyntaxProblemKind::MissingMappingValueIndicator => {
            "mapping key has no value indicator".to_owned()
        }
        YamlSyntaxProblemKind::MissingSequenceEntryIndicator => {
            "sequence item has no entry indicator".to_owned()
        }
        YamlSyntaxProblemKind::MissingFlowEntrySeparator => {
            "flow collection entries need a separator between them".to_owned()
        }
        YamlSyntaxProblemKind::UnexpectedToken { found } => {
            format!("unexpected {}", token_category(*found))
        }
        YamlSyntaxProblemKind::ContentAfterDocumentRoot => {
            "document has content after its root node".to_owned()
        }
        YamlSyntaxProblemKind::UndefinedAlias { name } => {
            format!("alias *{name} refers to no anchor")
        }
        YamlSyntaxProblemKind::DuplicateAnchor { name } => {
            format!("anchor &{name} is defined again")
        }
        YamlSyntaxProblemKind::UnusedAnchor { name } => {
            format!("anchor &{name} is defined and unused")
        }
        YamlSyntaxProblemKind::AliasWithProperties => {
            "alias cannot have an anchor or a tag".to_owned()
        }
        YamlSyntaxProblemKind::DuplicateNodeProperty { property } => match property {
            NodePropertyKind::Anchor => "node has a second anchor".to_owned(),
            NodePropertyKind::Tag => "node has a second tag".to_owned(),
        },
        YamlSyntaxProblemKind::DuplicateYamlDirective => {
            "document has a second YAML directive".to_owned()
        }
        YamlSyntaxProblemKind::UnsupportedYamlVersion { major, minor } => {
            format!("YAML version {major}.{minor} is unsupported")
        }
        YamlSyntaxProblemKind::DirectiveWithoutDocumentStart => {
            "directive has no document start marker after it".to_owned()
        }
        YamlSyntaxProblemKind::UndefinedTagHandle { handle } => {
            format!("tag handle {handle} is undefined")
        }
        YamlSyntaxProblemKind::DuplicateTagDirective { handle } => {
            format!("tag handle {handle} is declared again")
        }
        YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit } => {
            format!("nesting is deeper than the limit of {limit}")
        }
        YamlSyntaxProblemKind::NodeCountLimitExceeded { limit } => {
            format!("document has more nodes than the limit of {limit}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_category_has_a_name() {
        let names: Vec<_> = [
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
        .into_iter()
        .map(token_category)
        .collect();
        assert_eq!(names.len(), 20);
        assert!(names.iter().all(|name| !name.is_empty()));
    }

    #[test]
    fn characters_are_named_by_code_point() {
        assert_eq!(code_point('\t'), "U+0009");
        assert_eq!(code_point('\u{1F600}'), "U+1F600");
    }
}
