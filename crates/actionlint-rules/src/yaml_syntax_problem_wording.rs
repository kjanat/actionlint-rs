use actionlint_analysis::rule_interface::RuleCode;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_workflow_documents::file_dialects::YamlFeatureSupport;
use actionlint_workflow_documents::file_dialects::file_dialect;
use actionlint_workflow_documents::file_dialects::github_rejects_the_file_for_a_yaml_syntax_problem;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_yaml_syntax::GithubYamlVerdict;
use actionlint_yaml_syntax::NodePropertyKind;
use actionlint_yaml_syntax::ScalarQuote;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::YamlTokenCategory;

use crate::yaml_syntax_codes as codes;
use actionlint_analysis::identifiers::character_name as code_point;

pub(crate) fn yaml_syntax_problem_is_reported(
    verdict: GithubYamlVerdict,
    document: DocumentKind,
) -> bool {
    match verdict {
        GithubYamlVerdict::AcceptsLikeTheYamlSpecification => true,
        GithubYamlVerdict::RejectsTheFile
        | GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts
        | GithubYamlVerdict::AcceptsAgainstTheYamlSpecification => {
            github_rejects_the_file_for_a_yaml_syntax_problem(verdict, document)
        }
    }
}

pub(crate) fn names_an_anchor_in_a_dialect_that_rejects_every_anchor(
    kind: &YamlSyntaxProblemKind,
    document: DocumentKind,
) -> bool {
    file_dialect(document).anchors_and_aliases.value != YamlFeatureSupport::Supported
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
            wording.with_help("only %YAML and %TAG exist")
        }
        YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { .. } => {
            wording.with_help("use letters, digits, \"-\" and \"_\"")
        }
        YamlSyntaxProblemKind::EmptyAliasName | YamlSyntaxProblemKind::UndefinedAlias { .. } => {
            wording.with_help("put quotes around the text if the \"*\" belongs to it")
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
        | YamlSyntaxProblemKind::InvalidTag
        | YamlSyntaxProblemKind::UnterminatedVerbatimTag
        | YamlSyntaxProblemKind::BadIndentation
        | YamlSyntaxProblemKind::MissingMappingValueIndicator
        | YamlSyntaxProblemKind::MissingSequenceEntryIndicator
        | YamlSyntaxProblemKind::MissingFlowEntrySeparator
        | YamlSyntaxProblemKind::UnexpectedToken { .. }
        | YamlSyntaxProblemKind::ContentAfterDocumentRoot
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
            "this quote is never closed".to_owned(),
        ),
        YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText { quote, .. } => (
            &codes::QUOTE_CLOSES_SCALAR_INSIDE_ITS_TEXT,
            format!(
                "this quote ends the {} text, and there is more after it",
                match quote {
                    ScalarQuote::Single => "single-quoted",
                    ScalarQuote::Double => "double-quoted",
                }
            ),
        ),
        YamlSyntaxProblemKind::InvalidEscape { sequence } => (
            &codes::INVALID_ESCAPE,
            format!("{sequence} isn't an escape in double quotes"),
        ),
        YamlSyntaxProblemKind::TabInIndentation => (
            &codes::TAB_IN_INDENTATION,
            "this line is indented with a tab, YAML takes only spaces there".to_owned(),
        ),
        YamlSyntaxProblemKind::UnexpectedCharacter { character } => (
            &codes::UNEXPECTED_CHARACTER,
            format!(
                "text can't start with {} without quotes",
                code_point(*character)
            ),
        ),
        YamlSyntaxProblemKind::MappingValueNotAllowed => (
            &codes::MAPPING_VALUE_NOT_ALLOWED,
            "this \":\" starts another key inside a value".to_owned(),
        ),
        YamlSyntaxProblemKind::MappingKeyNotAllowed => (
            &codes::MAPPING_KEY_NOT_ALLOWED,
            "a \"?\" key can't start here".to_owned(),
        ),
        YamlSyntaxProblemKind::SequenceEntryNotAllowed => (
            &codes::SEQUENCE_ENTRY_NOT_ALLOWED,
            "a \"-\" list item can't start here".to_owned(),
        ),
        YamlSyntaxProblemKind::UnterminatedFlowCollection => (
            &codes::UNTERMINATED_FLOW_COLLECTION,
            "this bracket is never closed".to_owned(),
        ),
        YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character } => (
            &codes::UNMATCHED_FLOW_COLLECTION_END,
            format!(
                "{} has no opening bracket before it",
                code_point(*character)
            ),
        ),
        YamlSyntaxProblemKind::MismatchedFlowCollectionEnd { expected, found } => (
            &codes::MISMATCHED_FLOW_COLLECTION_END,
            format!(
                "this {} should be {}",
                code_point(*found),
                code_point(*expected)
            ),
        ),
        YamlSyntaxProblemKind::InvalidBlockScalarHeader => (
            &codes::INVALID_BLOCK_SCALAR_HEADER,
            "after \"|\" or \">\" this line can only have \"+\", \"-\", an indentation from 1 to 9 and a comment".to_owned(),
        ),
        YamlSyntaxProblemKind::InvalidDirective => {
            (&codes::INVALID_DIRECTIVE, "a %YAML line takes one version, a %TAG line takes a handle and a prefix".to_owned())
        }
        YamlSyntaxProblemKind::EmptyAnchorName => {
            (&codes::EMPTY_ANCHOR_NAME, "no anchor name follows \"&\"".to_owned())
        }
        YamlSyntaxProblemKind::EmptyAliasName => {
            (&codes::EMPTY_ALIAS_NAME, "no anchor name follows \"*\"".to_owned())
        }
        YamlSyntaxProblemKind::InvalidTag => (&codes::INVALID_TAG, "this YAML tag has no name, or a \"%\" without two hexadecimal digits after it".to_owned()),
        YamlSyntaxProblemKind::UnterminatedVerbatimTag => (
            &codes::UNTERMINATED_VERBATIM_TAG,
            "this YAML tag has no closing \">\"".to_owned(),
        ),
        YamlSyntaxProblemKind::BadIndentation => (
            &codes::BAD_INDENTATION,
            "this line is indented differently from the lines beside it".to_owned(),
        ),
        YamlSyntaxProblemKind::MissingMappingValueIndicator => (
            &codes::MISSING_MAPPING_VALUE_INDICATOR,
            "\":\" is missing after this key".to_owned(),
        ),
        YamlSyntaxProblemKind::MissingSequenceEntryIndicator => (
            &codes::MISSING_SEQUENCE_ENTRY_INDICATOR,
            "\"-\" is missing before this item".to_owned(),
        ),
        YamlSyntaxProblemKind::MissingFlowEntrySeparator => (
            &codes::MISSING_FLOW_ENTRY_SEPARATOR,
            "\",\" is missing between these items".to_owned(),
        ),
        YamlSyntaxProblemKind::UnexpectedToken { found } => (
            &codes::UNEXPECTED_TOKEN,
            format!("unexpected {} here", token_category_name(*found)),
        ),
        YamlSyntaxProblemKind::ContentAfterDocumentRoot => (
            &codes::CONTENT_AFTER_DOCUMENT_ROOT,
            "this text doesn't belong to a key, so every step that uses this action fails"
                .to_owned(),
        ),
        YamlSyntaxProblemKind::UndefinedAlias { name } => (
            &codes::UNDEFINED_ALIAS,
            format!("there is no &{name} before *{name}"),
        ),
        YamlSyntaxProblemKind::DuplicateAnchor { name } => (
            &codes::DUPLICATE_ANCHOR,
            format!("anchor &{name} is already defined above"),
        ),
        YamlSyntaxProblemKind::UnusedAnchor { name } => (
            &codes::UNUSED_ANCHOR,
            format!("nothing uses anchor &{name}"),
        ),
        YamlSyntaxProblemKind::AliasWithProperties => (
            &codes::ALIAS_WITH_PROPERTIES,
            "an alias can't have an anchor or a tag of its own".to_owned(),
        ),
        YamlSyntaxProblemKind::DuplicateNodeProperty { property } => (
            &codes::DUPLICATE_NODE_PROPERTY,
            match property {
                NodePropertyKind::Anchor => "this value already has an anchor".to_owned(),
                NodePropertyKind::Tag => "this value already has a YAML tag".to_owned(),
            },
        ),
        YamlSyntaxProblemKind::DuplicateYamlDirective => (
            &codes::DUPLICATE_YAML_DIRECTIVE,
            "this document already has a %YAML line".to_owned(),
        ),
        YamlSyntaxProblemKind::UnsupportedYamlVersion { major, minor } => (
            &codes::UNSUPPORTED_YAML_VERSION,
            format!("GitHub reads only YAML 1.1, this line asks for {major}.{minor}"),
        ),
        YamlSyntaxProblemKind::DirectiveWithoutDocumentStart => (
            &codes::DIRECTIVE_WITHOUT_DOCUMENT_START,
            "a \"---\" line is missing after this directive".to_owned(),
        ),
        YamlSyntaxProblemKind::UndefinedTagHandle { handle } => (
            &codes::UNDEFINED_TAG_HANDLE,
            format!("no %TAG line declares tag handle {handle}"),
        ),
        YamlSyntaxProblemKind::DuplicateTagDirective { handle } => (
            &codes::DUPLICATE_TAG_DIRECTIVE,
            format!("a %TAG line above already declares tag handle {handle}"),
        ),
        YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit } => (
            &codes::NESTING_DEPTH_LIMIT_EXCEEDED,
            format!(
                "actionlint stops at {limit} nested levels, and this file goes deeper"
            ),
        ),
        YamlSyntaxProblemKind::NodeCountLimitExceeded { limit } => (
            &codes::NODE_COUNT_LIMIT_EXCEEDED,
            format!("actionlint stops after {limit} YAML values, and this file has more"),
        ),
        YamlSyntaxProblemKind::UnknownDirective { name } => (
            &codes::UNKNOWN_DIRECTIVE,
            format!("directive %{name} is unknown"),
        ),
        YamlSyntaxProblemKind::NonSpecificTag => (
            &codes::NON_SPECIFIC_TAG,
            "\"!\" has no tag name after it".to_owned(),
        ),
        YamlSyntaxProblemKind::ColonInsideFlowPlainScalar => (
            &codes::COLON_INSIDE_FLOW_PLAIN_SCALAR,
            "a space is missing after \":\"".to_owned(),
        ),
        YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character } => (
            &codes::UNSUPPORTED_ANCHOR_NAME_CHARACTER,
            format!(
                "an anchor or alias name can't contain {}",
                code_point(*character)
            ),
        ),
        YamlSyntaxProblemKind::ValueIndicatorWithoutKey => (
            &codes::VALUE_INDICATOR_WITHOUT_KEY,
            "this \":\" has no key before it".to_owned(),
        ),
        YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument => (
            &codes::DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT,
            "\"...\" can't come before the content".to_owned(),
        ),
        YamlSyntaxProblemKind::MissingDocumentStartMarker => (
            &codes::MISSING_DOCUMENT_START_MARKER,
            "\"---\" is missing before this document".to_owned(),
        ),
        YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace => (
            &codes::COMMENT_WITHOUT_PRECEDING_WHITESPACE,
            "a space is missing before \"#\"".to_owned(),
        ),
        YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar => (
            &codes::ESCAPED_SINGLE_QUOTE_IN_DOUBLE_QUOTED_SCALAR,
            "a single quote in double-quoted text needs no backslash, YAML has no \\'".to_owned(),
        ),
        YamlSyntaxProblemKind::FlowContentLineNotIndented => (
            &codes::FLOW_CONTENT_LINE_NOT_INDENTED,
            "indent this line further than the key before the brackets".to_owned(),
        ),
        YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator => (
            &codes::PLAIN_SCALAR_DASH_BEFORE_FLOW_INDICATOR,
            "this \"-\" needs a space after it, or quotes around the text".to_owned(),
        ),
        YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { character } => (
            &codes::TAG_SUFFIX_CHARACTER_OUTSIDE_THE_YAML_SPECIFICATION,
            format!("this YAML tag name contains {}", code_point(*character)),
        ),
        YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument { handle } => (
            &codes::TAG_HANDLE_DECLARED_IN_AN_EARLIER_DOCUMENT,
            format!("only an earlier document declares tag handle {handle}"),
        ),
    }
}

pub(crate) fn token_category_name(category: YamlTokenCategory) -> &'static str {
    match category {
        YamlTokenCategory::StreamStart => "start of the file",
        YamlTokenCategory::StreamEnd => "end of the file",
        YamlTokenCategory::Directive => "directive",
        YamlTokenCategory::DocumentStart => "\"---\"",
        YamlTokenCategory::DocumentEnd => "\"...\"",
        YamlTokenCategory::BlockSequenceStart => "list",
        YamlTokenCategory::BlockMappingStart => "mapping",
        YamlTokenCategory::BlockEnd => "end of the indented block",
        YamlTokenCategory::FlowSequenceStart => "\"[\"",
        YamlTokenCategory::FlowSequenceEnd => "\"]\"",
        YamlTokenCategory::FlowMappingStart => "\"{\"",
        YamlTokenCategory::FlowMappingEnd => "\"}\"",
        YamlTokenCategory::BlockEntry => "\"-\"",
        YamlTokenCategory::FlowEntry => "\",\"",
        YamlTokenCategory::Key => "key",
        YamlTokenCategory::Value => "\":\"",
        YamlTokenCategory::Alias => "alias",
        YamlTokenCategory::Anchor => "anchor",
        YamlTokenCategory::Tag => "YAML tag",
        YamlTokenCategory::Scalar => "text",
    }
}
