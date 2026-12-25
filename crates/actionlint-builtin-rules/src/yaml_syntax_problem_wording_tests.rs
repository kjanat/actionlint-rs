use actionlint_diagnostic::Severity;
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_yaml_syntax::{
    GithubYamlVerdict, NodePropertyKind, ScalarQuote, YamlSyntaxProblemKind, YamlTokenCategory,
};

use crate::yaml_syntax_problem_wording::{
    token_category_name, yaml_syntax_problem_is_reported, yaml_syntax_problem_wording,
};

struct WordingCase {
    kind: YamlSyntaxProblemKind,
    code: &'static str,
    message: &'static str,
    help: Option<&'static str>,
    severity: Severity,
}

impl WordingCase {
    fn new(
        kind: YamlSyntaxProblemKind,
        code: &'static str,
        message: &'static str,
        severity: Severity,
    ) -> Self {
        Self {
            kind,
            code,
            message,
            help: None,
            severity,
        }
    }

    fn with_help(self, help: &'static str) -> Self {
        Self {
            help: Some(help),
            ..self
        }
    }
}

fn every_wording_case() -> Vec<WordingCase> {
    vec![
        WordingCase::new(
            YamlSyntaxProblemKind::UnterminatedQuotedScalar,
            "unterminated-quoted-scalar",
            "quoted scalar has no closing quote",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText {
                quote: ScalarQuote::Single,
                misread_text: Span::empty_at(ByteOffset::ZERO),
            },
            "quote-closes-scalar-inside-its-text",
            "the single-quoted text ends at this quote, and YAML reads the rest of the line as more YAML",
            Severity::Error,
        )
        .with_help("inside '…' write '' for a quote"),
        WordingCase::new(
            YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText {
                quote: ScalarQuote::Double,
                misread_text: Span::empty_at(ByteOffset::ZERO),
            },
            "quote-closes-scalar-inside-its-text",
            "the double-quoted text ends at this quote, and YAML reads the rest of the line as more YAML",
            Severity::Error,
        )
        .with_help(r#"inside "…" write \" for a quote"#),
        WordingCase::new(
            YamlSyntaxProblemKind::InvalidEscape {
                sequence: "\\q".to_owned(),
            },
            "invalid-escape",
            "escape sequence \\q is invalid in a double-quoted scalar",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::TabInIndentation,
            "tab-in-indentation",
            "indentation contains U+0009",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnexpectedCharacter { character: '@' },
            "unexpected-character",
            "U+0040 cannot start a token here",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MappingValueNotAllowed,
            "mapping-value-not-allowed",
            "mapping value is not allowed here",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MappingKeyNotAllowed,
            "mapping-key-not-allowed",
            "explicit mapping key is not allowed here",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::SequenceEntryNotAllowed,
            "sequence-entry-not-allowed",
            "sequence entry is not allowed here",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnterminatedFlowCollection,
            "unterminated-flow-collection",
            "flow collection is never closed",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character: ']' },
            "unmatched-flow-collection-end",
            "U+005D closes no flow collection",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MismatchedFlowCollectionEnd {
                expected: ']',
                found: '}',
            },
            "mismatched-flow-collection-end",
            "U+007D closes a flow collection that U+005D should close",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::InvalidBlockScalarHeader,
            "invalid-block-scalar-header",
            "block scalar header is invalid",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::InvalidDirective,
            "invalid-directive",
            "directive is invalid",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::EmptyAnchorName,
            "empty-anchor-name",
            "anchor has no name",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::EmptyAliasName,
            "empty-alias-name",
            "alias has no name",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::InvalidTag,
            "invalid-tag",
            "tag is invalid",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnterminatedVerbatimTag,
            "unterminated-verbatim-tag",
            "verbatim tag has no closing U+003E",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::BadIndentation,
            "bad-indentation",
            "content is indented inconsistently",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MissingMappingValueIndicator,
            "missing-mapping-value-indicator",
            "mapping key has no value indicator",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MissingSequenceEntryIndicator,
            "missing-sequence-entry-indicator",
            "sequence item has no entry indicator",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            "missing-flow-entry-separator",
            "flow collection entries need a separator between them",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnexpectedToken {
                found: YamlTokenCategory::FlowEntry,
            },
            "unexpected-token",
            "unexpected flow entry separator",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::ContentAfterDocumentRoot,
            "content-after-document-root",
            "the runner rejects content after the root node of an action manifest and fails the step that uses the action",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UndefinedAlias {
                name: "a".to_owned(),
            },
            "undefined-alias",
            "alias *a refers to no anchor",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateAnchor {
                name: "a".to_owned(),
            },
            "duplicate-anchor",
            "anchor &a is defined again",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnusedAnchor {
                name: "a".to_owned(),
            },
            "unused-anchor",
            "anchor &a is defined and unused",
            Severity::Information,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::AliasWithProperties,
            "alias-with-properties",
            "alias cannot have an anchor or a tag",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateNodeProperty {
                property: NodePropertyKind::Anchor,
            },
            "duplicate-node-property",
            "node has a second anchor",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateNodeProperty {
                property: NodePropertyKind::Tag,
            },
            "duplicate-node-property",
            "node has a second tag",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateYamlDirective,
            "duplicate-yaml-directive",
            "document has a second YAML directive",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnsupportedYamlVersion { major: 2, minor: 0 },
            "unsupported-yaml-version",
            "YAML version 2.0 is unsupported",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DirectiveWithoutDocumentStart,
            "directive-without-document-start",
            "directive has no document start marker after it",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UndefinedTagHandle {
                handle: "!e!".to_owned(),
            },
            "undefined-tag-handle",
            "tag handle !e! is undefined",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateTagDirective {
                handle: "!e!".to_owned(),
            },
            "duplicate-tag-directive",
            "tag handle !e! is declared again",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit: 2 },
            "nesting-depth-limit-exceeded",
            "the linter stopped reading at a nesting depth of 2, the limit of this linter",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::NodeCountLimitExceeded { limit: 3 },
            "node-count-limit-exceeded",
            "the linter stopped reading after 3 nodes, the limit of this linter",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnknownDirective {
                name: "FOO".to_owned(),
            },
            "unknown-directive",
            "GitHub rejects the directive %FOO",
            Severity::Error,
        )
        .with_help("it reads only %YAML and %TAG"),
        WordingCase::new(
            YamlSyntaxProblemKind::NonSpecificTag,
            "non-specific-tag",
            "the runner rejects the non-specific tag U+0021 without a suffix and fails the step that uses the action",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
            "colon-inside-flow-plain-scalar",
            "the runner rejects U+003A without a space after it in a flow plain scalar and fails the step using the action",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character: '.' },
            "unsupported-anchor-name-character",
            "GitHub rejects U+002E in an anchor or alias name",
            Severity::Error,
        )
        .with_help("it reads only ASCII letters, digits, U+002D and U+005F"),
        WordingCase::new(
            YamlSyntaxProblemKind::ValueIndicatorWithoutKey,
            "value-indicator-without-key",
            "GitHub rejects a mapping value indicator without a key before it",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument,
            "document-end-marker-before-any-document",
            "GitHub rejects a document end marker before the first document",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MissingDocumentStartMarker,
            "missing-document-start-marker",
            "the runner rejects a later document without a start marker and fails the step that uses the action",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
            "comment-without-preceding-whitespace",
            "comment has no whitespace before it",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar,
            "escaped-single-quote-in-double-quoted-scalar",
            "escape sequence \\' is not YAML",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            "flow-content-line-not-indented",
            "flow content line is not indented past its parent block",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator,
            "plain-scalar-dash-before-flow-indicator",
            "plain scalar starts with U+002D before a flow indicator",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { character: ',' },
            "tag-suffix-character-outside-the-yaml-specification",
            "tag suffix contains U+002C",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument {
                handle: "!e!".to_owned(),
            },
            "tag-handle-declared-in-an-earlier-document",
            "tag handle !e! is declared in an earlier document",
            Severity::Warning,
        ),
    ]
}

#[test]
fn every_yaml_syntax_problem_kind_has_a_code_a_severity_and_a_message() {
    for case in every_wording_case() {
        let (code, wording) = yaml_syntax_problem_wording(&case.kind);
        similar_asserts::assert_eq!(actual: code.name, expected: case.code, "{:?}", case.kind);
        similar_asserts::assert_eq!(actual: code.default_severity, expected: case.severity, "{:?}", case.kind);
        similar_asserts::assert_eq!(actual: wording.statement(), expected: case.message, "{:?}", case.kind);
        similar_asserts::assert_eq!(actual: wording.help(), expected: case.help, "{:?}", case.kind);
    }
}

#[test]
fn every_token_category_has_a_name() {
    let categories = [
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
    ];
    similar_asserts::assert_eq!(
        actual: categories
            .into_iter()
            .map(|category| (category, token_category_name(category)))
            .collect::<Vec<_>>(),
        expected: [
            (YamlTokenCategory::StreamStart, "start of stream"),
            (YamlTokenCategory::StreamEnd, "end of stream"),
            (YamlTokenCategory::Directive, "directive"),
            (YamlTokenCategory::DocumentStart, "document start marker"),
            (YamlTokenCategory::DocumentEnd, "document end marker"),
            (YamlTokenCategory::BlockSequenceStart, "block sequence"),
            (YamlTokenCategory::BlockMappingStart, "block mapping"),
            (YamlTokenCategory::BlockEnd, "end of block collection"),
            (YamlTokenCategory::FlowSequenceStart, "flow sequence start"),
            (YamlTokenCategory::FlowSequenceEnd, "flow sequence end"),
            (YamlTokenCategory::FlowMappingStart, "flow mapping start"),
            (YamlTokenCategory::FlowMappingEnd, "flow mapping end"),
            (YamlTokenCategory::BlockEntry, "sequence entry indicator"),
            (YamlTokenCategory::FlowEntry, "flow entry separator"),
            (YamlTokenCategory::Key, "mapping key"),
            (YamlTokenCategory::Value, "mapping value indicator"),
            (YamlTokenCategory::Alias, "alias"),
            (YamlTokenCategory::Anchor, "anchor"),
            (YamlTokenCategory::Tag, "tag"),
            (YamlTokenCategory::Scalar, "scalar"),
        ]
        .to_vec()
    );
}

#[test]
fn verdicts_decide_which_document_kinds_get_a_diagnostic() {
    let expectations = [
        (GithubYamlVerdict::RejectsTheFile, true, true),
        (
            GithubYamlVerdict::AcceptsLikeTheYamlSpecification,
            true,
            true,
        ),
        (
            GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts,
            false,
            true,
        ),
        (
            GithubYamlVerdict::AcceptsAgainstTheYamlSpecification,
            false,
            false,
        ),
    ];
    for (verdict, in_workflow, in_action_manifest) in expectations {
        similar_asserts::assert_eq!(
            actual: yaml_syntax_problem_is_reported(verdict, DocumentKind::Workflow),
            expected: in_workflow,
            "{verdict:?} in a workflow"
        );
        similar_asserts::assert_eq!(
            actual: yaml_syntax_problem_is_reported(verdict, DocumentKind::ActionManifest),
            expected: in_action_manifest,
            "{verdict:?} in an action manifest"
        );
    }
}
