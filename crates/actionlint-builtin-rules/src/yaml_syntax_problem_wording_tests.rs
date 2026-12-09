use actionlint_diagnostic::Severity;
use actionlint_workflow_lowering::DocumentKind;
use actionlint_yaml_syntax::{
    GithubYamlVerdict, NodePropertyKind, YamlSyntaxProblemKind, YamlTokenCategory,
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

fn every_wording_case() -> Vec<WordingCase> {
    vec![
        WordingCase {
            kind: YamlSyntaxProblemKind::UnterminatedQuotedScalar,
            code: "unterminated-quoted-scalar",
            message: "quoted scalar has no closing quote",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::InvalidEscape {
                sequence: "\\q".to_owned(),
            },
            code: "invalid-escape",
            message: "escape sequence \\q is invalid in a double-quoted scalar",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::TabInIndentation,
            code: "tab-in-indentation",
            message: "indentation contains U+0009",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnexpectedCharacter { character: '@' },
            code: "unexpected-character",
            message: "U+0040 cannot start a token here",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::MappingValueNotAllowed,
            code: "mapping-value-not-allowed",
            message: "mapping value is not allowed here",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::MappingKeyNotAllowed,
            code: "mapping-key-not-allowed",
            message: "explicit mapping key is not allowed here",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::SequenceEntryNotAllowed,
            code: "sequence-entry-not-allowed",
            message: "sequence entry is not allowed here",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnterminatedFlowCollection,
            code: "unterminated-flow-collection",
            message: "flow collection is never closed",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character: ']' },
            code: "unmatched-flow-collection-end",
            message: "U+005D closes no flow collection",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::MismatchedFlowCollectionEnd {
                expected: ']',
                found: '}',
            },
            code: "mismatched-flow-collection-end",
            message: "U+007D closes a flow collection that U+005D should close",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::InvalidBlockScalarHeader,
            code: "invalid-block-scalar-header",
            message: "block scalar header is invalid",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::InvalidDirective,
            code: "invalid-directive",
            message: "directive is invalid",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::EmptyAnchorName,
            code: "empty-anchor-name",
            message: "anchor has no name",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::EmptyAliasName,
            code: "empty-alias-name",
            message: "alias has no name",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::InvalidTag,
            code: "invalid-tag",
            message: "tag is invalid",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnterminatedVerbatimTag,
            code: "unterminated-verbatim-tag",
            message: "verbatim tag has no closing U+003E",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::BadIndentation,
            code: "bad-indentation",
            message: "content is indented inconsistently",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::MissingMappingValueIndicator,
            code: "missing-mapping-value-indicator",
            message: "mapping key has no value indicator",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::MissingSequenceEntryIndicator,
            code: "missing-sequence-entry-indicator",
            message: "sequence item has no entry indicator",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            code: "missing-flow-entry-separator",
            message: "flow collection entries need a separator between them",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnexpectedToken {
                found: YamlTokenCategory::FlowEntry,
            },
            code: "unexpected-token",
            message: "unexpected flow entry separator",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::ContentAfterDocumentRoot,
            code: "content-after-document-root",
            message: "document has content after its root node",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UndefinedAlias {
                name: "a".to_owned(),
            },
            code: "undefined-alias",
            message: "alias *a refers to no anchor",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::DuplicateAnchor {
                name: "a".to_owned(),
            },
            code: "duplicate-anchor",
            message: "anchor &a is defined again",
            help: None,
            severity: Severity::Warning,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnusedAnchor {
                name: "a".to_owned(),
            },
            code: "unused-anchor",
            message: "anchor &a is defined and unused",
            help: None,
            severity: Severity::Information,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::AliasWithProperties,
            code: "alias-with-properties",
            message: "alias cannot have an anchor or a tag",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::DuplicateNodeProperty {
                property: NodePropertyKind::Anchor,
            },
            code: "duplicate-node-property",
            message: "node has a second anchor",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::DuplicateNodeProperty {
                property: NodePropertyKind::Tag,
            },
            code: "duplicate-node-property",
            message: "node has a second tag",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::DuplicateYamlDirective,
            code: "duplicate-yaml-directive",
            message: "document has a second YAML directive",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnsupportedYamlVersion { major: 2, minor: 0 },
            code: "unsupported-yaml-version",
            message: "YAML version 2.0 is unsupported",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::DirectiveWithoutDocumentStart,
            code: "directive-without-document-start",
            message: "directive has no document start marker after it",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UndefinedTagHandle {
                handle: "!e!".to_owned(),
            },
            code: "undefined-tag-handle",
            message: "tag handle !e! is undefined",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::DuplicateTagDirective {
                handle: "!e!".to_owned(),
            },
            code: "duplicate-tag-directive",
            message: "tag handle !e! is declared again",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit: 2 },
            code: "nesting-depth-limit-exceeded",
            message: "the linter stopped reading at a nesting depth of 2, the limit of this linter",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::NodeCountLimitExceeded { limit: 3 },
            code: "node-count-limit-exceeded",
            message: "the linter stopped reading after 3 nodes, the limit of this linter",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnknownDirective {
                name: "FOO".to_owned(),
            },
            code: "unknown-directive",
            message: "GitHub rejects the directive %FOO",
            help: Some("it reads only %YAML and %TAG"),
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::NonSpecificTag,
            code: "non-specific-tag",
            message: "the runner rejects the non-specific tag U+0021 without a suffix",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
            code: "colon-inside-flow-plain-scalar",
            message: "the runner rejects U+003A inside a plain scalar in a flow collection unless a space follows it",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character: '.' },
            code: "unsupported-anchor-name-character",
            message: "GitHub rejects U+002E in an anchor or alias name",
            help: Some("it reads only ASCII letters, digits, U+002D and U+005F"),
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::ValueIndicatorWithoutKey,
            code: "value-indicator-without-key",
            message: "GitHub rejects a mapping value indicator without a key before it",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument,
            code: "document-end-marker-before-any-document",
            message: "GitHub rejects a document end marker before the first document",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::MissingDocumentStartMarker,
            code: "missing-document-start-marker",
            message: "GitHub rejects a document after the first one without a document start marker",
            help: None,
            severity: Severity::Error,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
            code: "comment-without-preceding-whitespace",
            message: "comment has no whitespace before it",
            help: None,
            severity: Severity::Warning,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar,
            code: "escaped-single-quote-in-double-quoted-scalar",
            message: "escape sequence \\' is not YAML",
            help: None,
            severity: Severity::Warning,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::FlowContentLineNotIndented,
            code: "flow-content-line-not-indented",
            message: "flow content line is not indented past its parent block",
            help: None,
            severity: Severity::Warning,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator,
            code: "plain-scalar-dash-before-flow-indicator",
            message: "plain scalar starts with U+002D before a flow indicator",
            help: None,
            severity: Severity::Warning,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification {
                character: ',',
            },
            code: "tag-suffix-character-outside-the-yaml-specification",
            message: "tag suffix contains U+002C",
            help: None,
            severity: Severity::Warning,
        },
        WordingCase {
            kind: YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument {
                handle: "!e!".to_owned(),
            },
            code: "tag-handle-declared-in-an-earlier-document",
            message: "tag handle !e! is declared in an earlier document",
            help: None,
            severity: Severity::Warning,
        },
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
