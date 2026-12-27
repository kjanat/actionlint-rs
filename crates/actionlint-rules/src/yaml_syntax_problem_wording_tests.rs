use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_yaml_syntax::GithubYamlVerdict;
use actionlint_yaml_syntax::NodePropertyKind;
use actionlint_yaml_syntax::ScalarQuote;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::YamlTokenCategory;

use crate::yaml_syntax_problem_wording::token_category_name;
use crate::yaml_syntax_problem_wording::yaml_syntax_problem_is_reported;
use crate::yaml_syntax_problem_wording::yaml_syntax_problem_wording;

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
            "this quote is never closed",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText {
                quote: ScalarQuote::Single,
                misread_text: Span::empty_at(ByteOffset::ZERO),
            },
            "quote-closes-scalar-inside-its-text",
            "this quote ends the single-quoted text, and there is more after it",
            Severity::Error,
        )
        .with_help("inside '…' write '' for a quote"),
        WordingCase::new(
            YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText {
                quote: ScalarQuote::Double,
                misread_text: Span::empty_at(ByteOffset::ZERO),
            },
            "quote-closes-scalar-inside-its-text",
            "this quote ends the double-quoted text, and there is more after it",
            Severity::Error,
        )
        .with_help(r#"inside "…" write \" for a quote"#),
        WordingCase::new(
            YamlSyntaxProblemKind::InvalidEscape {
                sequence: "\\q".to_owned(),
            },
            "invalid-escape",
            "\\q isn't an escape in double quotes",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::TabInIndentation,
            "tab-in-indentation",
            "this line is indented with a tab, YAML takes only spaces there",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnexpectedCharacter { character: '@' },
            "unexpected-character",
            "text can't start with \"@\" without quotes",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MappingValueNotAllowed,
            "mapping-value-not-allowed",
            "this \":\" starts another key inside a value",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MappingKeyNotAllowed,
            "mapping-key-not-allowed",
            "a \"?\" key can't start here",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::SequenceEntryNotAllowed,
            "sequence-entry-not-allowed",
            "a \"-\" list item can't start here",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnterminatedFlowCollection,
            "unterminated-flow-collection",
            "this bracket is never closed",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character: ']' },
            "unmatched-flow-collection-end",
            "\"]\" has no opening bracket before it",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MismatchedFlowCollectionEnd {
                expected: ']',
                found: '}',
            },
            "mismatched-flow-collection-end",
            "this \"}\" should be \"]\"",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::InvalidBlockScalarHeader,
            "invalid-block-scalar-header",
            "after \"|\" or \">\" this line can only have \"+\", \"-\", an indentation from 1 to 9 and a comment",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::InvalidDirective,
            "invalid-directive",
            "a %YAML line takes one version, a %TAG line takes a handle and a prefix",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::EmptyAnchorName,
            "empty-anchor-name",
            "no anchor name follows \"&\"",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::EmptyAliasName,
            "empty-alias-name",
            "no anchor name follows \"*\"",
            Severity::Error,
        )
        .with_help("put quotes around the text if the \"*\" belongs to it"),
        WordingCase::new(
            YamlSyntaxProblemKind::InvalidTag,
            "invalid-tag",
            "this YAML tag has no name, or a \"%\" without two hexadecimal digits after it",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnterminatedVerbatimTag,
            "unterminated-verbatim-tag",
            "this YAML tag has no closing \">\"",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::BadIndentation,
            "bad-indentation",
            "this line is indented differently from the lines beside it",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MissingMappingValueIndicator,
            "missing-mapping-value-indicator",
            "\":\" is missing after this key",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MissingSequenceEntryIndicator,
            "missing-sequence-entry-indicator",
            "\"-\" is missing before this item",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            "missing-flow-entry-separator",
            "\",\" is missing between these items",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnexpectedToken {
                found: YamlTokenCategory::FlowEntry,
            },
            "unexpected-token",
            "unexpected \",\" here",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::ContentAfterDocumentRoot,
            "content-after-document-root",
            "this text doesn't belong to a key, so every step that uses this action fails",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UndefinedAlias {
                name: "a".to_owned(),
            },
            "undefined-alias",
            "there is no &a before *a",
            Severity::Error,
        )
        .with_help("put quotes around the text if the \"*\" belongs to it"),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateAnchor {
                name: "a".to_owned(),
            },
            "duplicate-anchor",
            "anchor &a is already defined above",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnusedAnchor {
                name: "a".to_owned(),
            },
            "unused-anchor",
            "nothing uses anchor &a",
            Severity::Information,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::AliasWithProperties,
            "alias-with-properties",
            "an alias can't have an anchor or a tag of its own",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateNodeProperty {
                property: NodePropertyKind::Anchor,
            },
            "duplicate-node-property",
            "this value already has an anchor",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateNodeProperty {
                property: NodePropertyKind::Tag,
            },
            "duplicate-node-property",
            "this value already has a YAML tag",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateYamlDirective,
            "duplicate-yaml-directive",
            "this document already has a %YAML line",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnsupportedYamlVersion { major: 2, minor: 0 },
            "unsupported-yaml-version",
            "GitHub reads only YAML 1.1, this line asks for 2.0",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DirectiveWithoutDocumentStart,
            "directive-without-document-start",
            "a \"---\" line is missing after this directive",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UndefinedTagHandle {
                handle: "!e!".to_owned(),
            },
            "undefined-tag-handle",
            "no %TAG line declares tag handle !e!",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DuplicateTagDirective {
                handle: "!e!".to_owned(),
            },
            "duplicate-tag-directive",
            "a %TAG line above already declares tag handle !e!",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit: 2 },
            "nesting-depth-limit-exceeded",
            "actionlint stops at 2 nested levels, and this file goes deeper",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::NodeCountLimitExceeded { limit: 3 },
            "node-count-limit-exceeded",
            "actionlint stops after 3 YAML values, and this file has more",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnknownDirective {
                name: "FOO".to_owned(),
            },
            "unknown-directive",
            "directive %FOO is unknown",
            Severity::Error,
        )
        .with_help("only %YAML and %TAG exist"),
        WordingCase::new(
            YamlSyntaxProblemKind::NonSpecificTag,
            "non-specific-tag",
            "\"!\" has no tag name after it",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
            "colon-inside-flow-plain-scalar",
            "a space is missing after \":\"",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character: '.' },
            "unsupported-anchor-name-character",
            "an anchor or alias name can't contain \".\"",
            Severity::Error,
        )
        .with_help("use letters, digits, \"-\" and \"_\""),
        WordingCase::new(
            YamlSyntaxProblemKind::ValueIndicatorWithoutKey,
            "value-indicator-without-key",
            "this \":\" has no key before it",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument,
            "document-end-marker-before-any-document",
            "\"...\" can't come before the content",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::MissingDocumentStartMarker,
            "missing-document-start-marker",
            "\"---\" is missing before this document",
            Severity::Error,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
            "comment-without-preceding-whitespace",
            "a space is missing before \"#\"",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar,
            "escaped-single-quote-in-double-quoted-scalar",
            "a single quote in double-quoted text needs no backslash, YAML has no \\'",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            "flow-content-line-not-indented",
            "indent this line further than the key before the brackets",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator,
            "plain-scalar-dash-before-flow-indicator",
            "this \"-\" needs a space after it, or quotes around the text",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { character: ',' },
            "tag-suffix-character-outside-the-yaml-specification",
            "this YAML tag name contains \",\"",
            Severity::Warning,
        ),
        WordingCase::new(
            YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument {
                handle: "!e!".to_owned(),
            },
            "tag-handle-declared-in-an-earlier-document",
            "only an earlier document declares tag handle !e!",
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
            (YamlTokenCategory::StreamStart, "start of the file"),
            (YamlTokenCategory::StreamEnd, "end of the file"),
            (YamlTokenCategory::Directive, "directive"),
            (YamlTokenCategory::DocumentStart, "\"---\""),
            (YamlTokenCategory::DocumentEnd, "\"...\""),
            (YamlTokenCategory::BlockSequenceStart, "list"),
            (YamlTokenCategory::BlockMappingStart, "mapping"),
            (YamlTokenCategory::BlockEnd, "end of the indented block"),
            (YamlTokenCategory::FlowSequenceStart, "\"[\""),
            (YamlTokenCategory::FlowSequenceEnd, "\"]\""),
            (YamlTokenCategory::FlowMappingStart, "\"{\""),
            (YamlTokenCategory::FlowMappingEnd, "\"}\""),
            (YamlTokenCategory::BlockEntry, "\"-\""),
            (YamlTokenCategory::FlowEntry, "\",\""),
            (YamlTokenCategory::Key, "key"),
            (YamlTokenCategory::Value, "\":\""),
            (YamlTokenCategory::Alias, "alias"),
            (YamlTokenCategory::Anchor, "anchor"),
            (YamlTokenCategory::Tag, "YAML tag"),
            (YamlTokenCategory::Scalar, "text"),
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
