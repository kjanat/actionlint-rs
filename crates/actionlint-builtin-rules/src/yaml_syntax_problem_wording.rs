use actionlint_diagnostic::DiagnosticWording;
use actionlint_rule_api::RuleCode;
use actionlint_workflow_documents::file_dialects::{Support, file_dialect};
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_yaml_syntax::{
    GithubYamlVerdict, NodePropertyKind, ScalarQuote, YamlSyntaxProblemKind, YamlTokenCategory,
};

use crate::syntax_check::code_point;
use crate::yaml_syntax_codes as codes;

pub(crate) fn yaml_syntax_problem_is_reported(
    verdict: GithubYamlVerdict,
    document: DocumentKind,
) -> bool {
    match (verdict, document) {
        (
            GithubYamlVerdict::RejectsTheFile | GithubYamlVerdict::AcceptsLikeTheYamlSpecification,
            DocumentKind::Workflow | DocumentKind::ActionManifest,
        )
        | (
            GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts,
            DocumentKind::ActionManifest,
        ) => true,
        (GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts, DocumentKind::Workflow)
        | (
            GithubYamlVerdict::AcceptsAgainstTheYamlSpecification,
            DocumentKind::Workflow | DocumentKind::ActionManifest,
        ) => false,
    }
}

pub(crate) fn names_an_anchor_in_a_dialect_that_rejects_every_anchor(
    kind: &YamlSyntaxProblemKind,
    document: DocumentKind,
) -> bool {
    file_dialect(document).anchors_and_aliases.value != Support::Supported
        && matches!(
            kind,
            YamlSyntaxProblemKind::UnusedAnchor { .. }
                | YamlSyntaxProblemKind::DuplicateAnchor { .. }
        )
}

pub(crate) fn yaml_syntax_problem_wording(
    kind: &YamlSyntaxProblemKind,
) -> (&'static RuleCode, DiagnosticWording) {
    let (code, statement) = yaml_syntax_problem_statement(kind);
    let wording = DiagnosticWording::stating(statement);
    let wording = match kind {
        YamlSyntaxProblemKind::UnknownDirective { .. } => {
            wording.with_help("it reads only %YAML and %TAG")
        }
        YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { .. } => {
            wording.with_help("it reads only ASCII letters, digits, U+002D and U+005F")
        }
        YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText { quote, .. } => {
            wording.with_help(match quote {
                ScalarQuote::Single => "inside '…' write '' for a quote",
                ScalarQuote::Double => "inside \"…\" write \\\" for a quote",
            })
        }
        YamlSyntaxProblemKind::UnterminatedQuotedScalar
        | YamlSyntaxProblemKind::InvalidEscape { .. }
        | YamlSyntaxProblemKind::TabInIndentation
        | YamlSyntaxProblemKind::UnexpectedCharacter { .. }
        | YamlSyntaxProblemKind::MappingValueNotAllowed
        | YamlSyntaxProblemKind::MappingKeyNotAllowed
        | YamlSyntaxProblemKind::SequenceEntryNotAllowed
        | YamlSyntaxProblemKind::UnterminatedFlowCollection
        | YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { .. }
        | YamlSyntaxProblemKind::MismatchedFlowCollectionEnd { .. }
        | YamlSyntaxProblemKind::InvalidBlockScalarHeader
        | YamlSyntaxProblemKind::InvalidDirective
        | YamlSyntaxProblemKind::EmptyAnchorName
        | YamlSyntaxProblemKind::EmptyAliasName
        | YamlSyntaxProblemKind::InvalidTag
        | YamlSyntaxProblemKind::UnterminatedVerbatimTag
        | YamlSyntaxProblemKind::BadIndentation
        | YamlSyntaxProblemKind::MissingMappingValueIndicator
        | YamlSyntaxProblemKind::MissingSequenceEntryIndicator
        | YamlSyntaxProblemKind::MissingFlowEntrySeparator
        | YamlSyntaxProblemKind::UnexpectedToken { .. }
        | YamlSyntaxProblemKind::ContentAfterDocumentRoot
        | YamlSyntaxProblemKind::UndefinedAlias { .. }
        | YamlSyntaxProblemKind::DuplicateAnchor { .. }
        | YamlSyntaxProblemKind::UnusedAnchor { .. }
        | YamlSyntaxProblemKind::AliasWithProperties
        | YamlSyntaxProblemKind::DuplicateNodeProperty { .. }
        | YamlSyntaxProblemKind::DuplicateYamlDirective
        | YamlSyntaxProblemKind::UnsupportedYamlVersion { .. }
        | YamlSyntaxProblemKind::DirectiveWithoutDocumentStart
        | YamlSyntaxProblemKind::UndefinedTagHandle { .. }
        | YamlSyntaxProblemKind::DuplicateTagDirective { .. }
        | YamlSyntaxProblemKind::NestingDepthLimitExceeded { .. }
        | YamlSyntaxProblemKind::NodeCountLimitExceeded { .. }
        | YamlSyntaxProblemKind::NonSpecificTag
        | YamlSyntaxProblemKind::ColonInsideFlowPlainScalar
        | YamlSyntaxProblemKind::ValueIndicatorWithoutKey
        | YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument
        | YamlSyntaxProblemKind::MissingDocumentStartMarker
        | YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace
        | YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar
        | YamlSyntaxProblemKind::FlowContentLineNotIndented
        | YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator
        | YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { .. }
        | YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument { .. } => wording,
    };
    (code, wording)
}

fn yaml_syntax_problem_statement(kind: &YamlSyntaxProblemKind) -> (&'static RuleCode, String) {
    match kind {
        YamlSyntaxProblemKind::UnterminatedQuotedScalar => (
            &codes::UNTERMINATED_QUOTED_SCALAR,
            "quoted scalar has no closing quote".to_owned(),
        ),
        YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText { quote, .. } => (
            &codes::QUOTE_CLOSES_SCALAR_INSIDE_ITS_TEXT,
            format!(
                "the {} text ends at this quote, and YAML reads the rest of the line as more YAML",
                match quote {
                    ScalarQuote::Single => "single-quoted",
                    ScalarQuote::Double => "double-quoted",
                }
            ),
        ),
        YamlSyntaxProblemKind::InvalidEscape { sequence } => (
            &codes::INVALID_ESCAPE,
            format!("escape sequence {sequence} is invalid in a double-quoted scalar"),
        ),
        YamlSyntaxProblemKind::TabInIndentation => (
            &codes::TAB_IN_INDENTATION,
            "indentation contains U+0009".to_owned(),
        ),
        YamlSyntaxProblemKind::UnexpectedCharacter { character } => (
            &codes::UNEXPECTED_CHARACTER,
            format!("{} cannot start a token here", code_point(*character)),
        ),
        YamlSyntaxProblemKind::MappingValueNotAllowed => (
            &codes::MAPPING_VALUE_NOT_ALLOWED,
            "mapping value is not allowed here".to_owned(),
        ),
        YamlSyntaxProblemKind::MappingKeyNotAllowed => (
            &codes::MAPPING_KEY_NOT_ALLOWED,
            "explicit mapping key is not allowed here".to_owned(),
        ),
        YamlSyntaxProblemKind::SequenceEntryNotAllowed => (
            &codes::SEQUENCE_ENTRY_NOT_ALLOWED,
            "sequence entry is not allowed here".to_owned(),
        ),
        YamlSyntaxProblemKind::UnterminatedFlowCollection => (
            &codes::UNTERMINATED_FLOW_COLLECTION,
            "flow collection is never closed".to_owned(),
        ),
        YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character } => (
            &codes::UNMATCHED_FLOW_COLLECTION_END,
            format!("{} closes no flow collection", code_point(*character)),
        ),
        YamlSyntaxProblemKind::MismatchedFlowCollectionEnd { expected, found } => (
            &codes::MISMATCHED_FLOW_COLLECTION_END,
            format!(
                "{} closes a flow collection that {} should close",
                code_point(*found),
                code_point(*expected)
            ),
        ),
        YamlSyntaxProblemKind::InvalidBlockScalarHeader => (
            &codes::INVALID_BLOCK_SCALAR_HEADER,
            "block scalar header is invalid".to_owned(),
        ),
        YamlSyntaxProblemKind::InvalidDirective => (
            &codes::INVALID_DIRECTIVE,
            "directive is invalid".to_owned(),
        ),
        YamlSyntaxProblemKind::EmptyAnchorName => (
            &codes::EMPTY_ANCHOR_NAME,
            "anchor has no name".to_owned(),
        ),
        YamlSyntaxProblemKind::EmptyAliasName => {
            (&codes::EMPTY_ALIAS_NAME, "alias has no name".to_owned())
        }
        YamlSyntaxProblemKind::InvalidTag => (&codes::INVALID_TAG, "tag is invalid".to_owned()),
        YamlSyntaxProblemKind::UnterminatedVerbatimTag => (
            &codes::UNTERMINATED_VERBATIM_TAG,
            "verbatim tag has no closing U+003E".to_owned(),
        ),
        YamlSyntaxProblemKind::BadIndentation => (
            &codes::BAD_INDENTATION,
            "content is indented inconsistently".to_owned(),
        ),
        YamlSyntaxProblemKind::MissingMappingValueIndicator => (
            &codes::MISSING_MAPPING_VALUE_INDICATOR,
            "mapping key has no value indicator".to_owned(),
        ),
        YamlSyntaxProblemKind::MissingSequenceEntryIndicator => (
            &codes::MISSING_SEQUENCE_ENTRY_INDICATOR,
            "sequence item has no entry indicator".to_owned(),
        ),
        YamlSyntaxProblemKind::MissingFlowEntrySeparator => (
            &codes::MISSING_FLOW_ENTRY_SEPARATOR,
            "flow collection entries need a separator between them".to_owned(),
        ),
        YamlSyntaxProblemKind::UnexpectedToken { found } => (
            &codes::UNEXPECTED_TOKEN,
            format!("unexpected {}", token_category_name(*found)),
        ),
        YamlSyntaxProblemKind::ContentAfterDocumentRoot => (
            &codes::CONTENT_AFTER_DOCUMENT_ROOT,
            "the runner rejects content after the root node of an action manifest and fails the step that uses the action".to_owned(),
        ),
        YamlSyntaxProblemKind::UndefinedAlias { name } => (
            &codes::UNDEFINED_ALIAS,
            format!("alias *{name} refers to no anchor"),
        ),
        YamlSyntaxProblemKind::DuplicateAnchor { name } => (
            &codes::DUPLICATE_ANCHOR,
            format!("anchor &{name} is defined again"),
        ),
        YamlSyntaxProblemKind::UnusedAnchor { name } => (
            &codes::UNUSED_ANCHOR,
            format!("anchor &{name} is defined and unused"),
        ),
        YamlSyntaxProblemKind::AliasWithProperties => (
            &codes::ALIAS_WITH_PROPERTIES,
            "alias cannot have an anchor or a tag".to_owned(),
        ),
        YamlSyntaxProblemKind::DuplicateNodeProperty { property } => (
            &codes::DUPLICATE_NODE_PROPERTY,
            match property {
                NodePropertyKind::Anchor => "node has a second anchor".to_owned(),
                NodePropertyKind::Tag => "node has a second tag".to_owned(),
            },
        ),
        YamlSyntaxProblemKind::DuplicateYamlDirective => (
            &codes::DUPLICATE_YAML_DIRECTIVE,
            "document has a second YAML directive".to_owned(),
        ),
        YamlSyntaxProblemKind::UnsupportedYamlVersion { major, minor } => (
            &codes::UNSUPPORTED_YAML_VERSION,
            format!("YAML version {major}.{minor} is unsupported"),
        ),
        YamlSyntaxProblemKind::DirectiveWithoutDocumentStart => (
            &codes::DIRECTIVE_WITHOUT_DOCUMENT_START,
            "directive has no document start marker after it".to_owned(),
        ),
        YamlSyntaxProblemKind::UndefinedTagHandle { handle } => (
            &codes::UNDEFINED_TAG_HANDLE,
            format!("tag handle {handle} is undefined"),
        ),
        YamlSyntaxProblemKind::DuplicateTagDirective { handle } => (
            &codes::DUPLICATE_TAG_DIRECTIVE,
            format!("tag handle {handle} is declared again"),
        ),
        YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit } => (
            &codes::NESTING_DEPTH_LIMIT_EXCEEDED,
            format!(
                "the linter stopped reading at a nesting depth of {limit}, the limit of this \
                 linter"
            ),
        ),
        YamlSyntaxProblemKind::NodeCountLimitExceeded { limit } => (
            &codes::NODE_COUNT_LIMIT_EXCEEDED,
            format!("the linter stopped reading after {limit} nodes, the limit of this linter"),
        ),
        YamlSyntaxProblemKind::UnknownDirective { name } => (
            &codes::UNKNOWN_DIRECTIVE,
            format!("GitHub rejects the directive %{name}"),
        ),
        YamlSyntaxProblemKind::NonSpecificTag => (
            &codes::NON_SPECIFIC_TAG,
            "the runner rejects the non-specific tag U+0021 without a suffix and fails the step that uses the action".to_owned(),
        ),
        YamlSyntaxProblemKind::ColonInsideFlowPlainScalar => (
            &codes::COLON_INSIDE_FLOW_PLAIN_SCALAR,
            "the runner rejects U+003A without a space after it in a flow plain scalar and fails the step using the action".to_owned(),
        ),
        YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character } => (
            &codes::UNSUPPORTED_ANCHOR_NAME_CHARACTER,
            format!(
                "GitHub rejects {} in an anchor or alias name",
                code_point(*character)
            ),
        ),
        YamlSyntaxProblemKind::ValueIndicatorWithoutKey => (
            &codes::VALUE_INDICATOR_WITHOUT_KEY,
            "GitHub rejects a mapping value indicator without a key before it".to_owned(),
        ),
        YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument => (
            &codes::DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT,
            "GitHub rejects a document end marker before the first document".to_owned(),
        ),
        YamlSyntaxProblemKind::MissingDocumentStartMarker => (
            &codes::MISSING_DOCUMENT_START_MARKER,
            "the runner rejects a later document without a start marker and fails the step that uses the action"
                .to_owned(),
        ),
        YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace => (
            &codes::COMMENT_WITHOUT_PRECEDING_WHITESPACE,
            "comment has no whitespace before it".to_owned(),
        ),
        YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar => (
            &codes::ESCAPED_SINGLE_QUOTE_IN_DOUBLE_QUOTED_SCALAR,
            "escape sequence \\' is not YAML".to_owned(),
        ),
        YamlSyntaxProblemKind::FlowContentLineNotIndented => (
            &codes::FLOW_CONTENT_LINE_NOT_INDENTED,
            "flow content line is not indented past its parent block".to_owned(),
        ),
        YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator => (
            &codes::PLAIN_SCALAR_DASH_BEFORE_FLOW_INDICATOR,
            "plain scalar starts with U+002D before a flow indicator".to_owned(),
        ),
        YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { character } => (
            &codes::TAG_SUFFIX_CHARACTER_OUTSIDE_THE_YAML_SPECIFICATION,
            format!("tag suffix contains {}", code_point(*character)),
        ),
        YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument { handle } => (
            &codes::TAG_HANDLE_DECLARED_IN_AN_EARLIER_DOCUMENT,
            format!("tag handle {handle} is declared in an earlier document"),
        ),
    }
}

pub(crate) fn token_category_name(category: YamlTokenCategory) -> &'static str {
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
