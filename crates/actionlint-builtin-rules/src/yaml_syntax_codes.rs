use actionlint_diagnostic::Severity;
use actionlint_rule_api::{GithubRunEffect, RuleCode};

const fn rejected_by_github(name: &'static str) -> RuleCode {
    RuleCode::new(
        name,
        Severity::Error,
        GithubRunEffect::RunFailsAtLoadOrStartup,
    )
}

const fn fails_the_step_that_uses_the_action(name: &'static str) -> RuleCode {
    RuleCode::new(
        name,
        Severity::Error,
        GithubRunEffect::StepFailsWhenTheRunnerLoadsTheAction,
    )
}

const fn stops_the_linter(name: &'static str) -> RuleCode {
    RuleCode::new(name, Severity::Error, GithubRunEffect::NoEffectOnTheRun)
}

const fn accepted_by_github(name: &'static str, default_severity: Severity) -> RuleCode {
    RuleCode::new(name, default_severity, GithubRunEffect::NoEffectOnTheRun)
}

pub const UNTERMINATED_QUOTED_SCALAR: RuleCode = rejected_by_github("unterminated-quoted-scalar");
pub const QUOTE_CLOSES_SCALAR_INSIDE_ITS_TEXT: RuleCode =
    rejected_by_github("quote-closes-scalar-inside-its-text");
pub const INVALID_ESCAPE: RuleCode = rejected_by_github("invalid-escape");
pub const TAB_IN_INDENTATION: RuleCode = rejected_by_github("tab-in-indentation");
pub const UNEXPECTED_CHARACTER: RuleCode = rejected_by_github("unexpected-character");
pub const MAPPING_VALUE_NOT_ALLOWED: RuleCode = rejected_by_github("mapping-value-not-allowed");
pub const MAPPING_KEY_NOT_ALLOWED: RuleCode = rejected_by_github("mapping-key-not-allowed");
pub const SEQUENCE_ENTRY_NOT_ALLOWED: RuleCode = rejected_by_github("sequence-entry-not-allowed");
pub const UNTERMINATED_FLOW_COLLECTION: RuleCode =
    rejected_by_github("unterminated-flow-collection");
pub const UNMATCHED_FLOW_COLLECTION_END: RuleCode =
    rejected_by_github("unmatched-flow-collection-end");
pub const MISMATCHED_FLOW_COLLECTION_END: RuleCode =
    rejected_by_github("mismatched-flow-collection-end");
pub const INVALID_BLOCK_SCALAR_HEADER: RuleCode = rejected_by_github("invalid-block-scalar-header");
pub const INVALID_DIRECTIVE: RuleCode = rejected_by_github("invalid-directive");
pub const EMPTY_ANCHOR_NAME: RuleCode = rejected_by_github("empty-anchor-name");
pub const EMPTY_ALIAS_NAME: RuleCode = rejected_by_github("empty-alias-name");
pub const INVALID_TAG: RuleCode = rejected_by_github("invalid-tag");
pub const UNTERMINATED_VERBATIM_TAG: RuleCode = rejected_by_github("unterminated-verbatim-tag");
pub const BAD_INDENTATION: RuleCode = rejected_by_github("bad-indentation");
pub const MISSING_MAPPING_VALUE_INDICATOR: RuleCode =
    rejected_by_github("missing-mapping-value-indicator");
pub const MISSING_SEQUENCE_ENTRY_INDICATOR: RuleCode =
    rejected_by_github("missing-sequence-entry-indicator");
pub const MISSING_FLOW_ENTRY_SEPARATOR: RuleCode =
    rejected_by_github("missing-flow-entry-separator");
pub const UNEXPECTED_TOKEN: RuleCode = rejected_by_github("unexpected-token");
/// GitHub reads the first document of a workflow file up to its root node and ignores the rest.
/// The runner rejects an action manifest with content after its root node.
///
/// ```yaml
/// jobs:
///   probe:
///     runs-on: ubuntu-slim
///     steps:
///       - run: echo probe
/// --- "a" "b"
/// ```
///
/// The run succeeded. A workflow file that holds only `"a" "b"` failed with "Unexpected value
/// 'a'", as one that holds `"a"` did.
pub const CONTENT_AFTER_DOCUMENT_ROOT: RuleCode =
    fails_the_step_that_uses_the_action("content-after-document-root");
pub const UNDEFINED_ALIAS: RuleCode = rejected_by_github("undefined-alias");
pub const DUPLICATE_ANCHOR: RuleCode = accepted_by_github("duplicate-anchor", Severity::Warning);
pub const UNUSED_ANCHOR: RuleCode = accepted_by_github("unused-anchor", Severity::Information);
pub const ALIAS_WITH_PROPERTIES: RuleCode = rejected_by_github("alias-with-properties");
pub const DUPLICATE_NODE_PROPERTY: RuleCode = rejected_by_github("duplicate-node-property");
pub const DUPLICATE_YAML_DIRECTIVE: RuleCode = rejected_by_github("duplicate-yaml-directive");
pub const UNSUPPORTED_YAML_VERSION: RuleCode = rejected_by_github("unsupported-yaml-version");
pub const DIRECTIVE_WITHOUT_DOCUMENT_START: RuleCode =
    rejected_by_github("directive-without-document-start");
pub const UNDEFINED_TAG_HANDLE: RuleCode = rejected_by_github("undefined-tag-handle");
pub const DUPLICATE_TAG_DIRECTIVE: RuleCode = rejected_by_github("duplicate-tag-directive");
pub const NESTING_DEPTH_LIMIT_EXCEEDED: RuleCode = stops_the_linter("nesting-depth-limit-exceeded");
pub const NODE_COUNT_LIMIT_EXCEEDED: RuleCode = stops_the_linter("node-count-limit-exceeded");
pub const UNKNOWN_DIRECTIVE: RuleCode = rejected_by_github("unknown-directive");
/// An action manifest with a bare `!` tag fails the step that uses the action.
///
/// ```yaml
/// name: ! probe
/// ```
///
/// The step failed with "Unexpected type '' encountered while reading 'action manifest root'". A
/// workflow file with the same tag ran.
pub const NON_SPECIFIC_TAG: RuleCode = fails_the_step_that_uses_the_action("non-specific-tag");
/// An action manifest with `:` inside a plain scalar in a flow collection fails the step that
/// uses the action.
///
/// ```yaml
/// env: { PROBE: a:b }
/// ```
///
/// The step failed with "Unexpected type '' encountered while reading 'action manifest root'". A
/// workflow file with the same value ran.
pub const COLON_INSIDE_FLOW_PLAIN_SCALAR: RuleCode =
    fails_the_step_that_uses_the_action("colon-inside-flow-plain-scalar");
pub const UNSUPPORTED_ANCHOR_NAME_CHARACTER: RuleCode =
    rejected_by_github("unsupported-anchor-name-character");
pub const VALUE_INDICATOR_WITHOUT_KEY: RuleCode = rejected_by_github("value-indicator-without-key");
pub const DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT: RuleCode =
    rejected_by_github("document-end-marker-before-any-document");
/// GitHub ignores a document without a start marker after the first document of a workflow file.
///
/// ```yaml
///       - run: echo probe
/// ...
/// probe
/// ```
///
/// The run succeeded.
pub const MISSING_DOCUMENT_START_MARKER: RuleCode =
    fails_the_step_that_uses_the_action("missing-document-start-marker");
pub const COMMENT_WITHOUT_PRECEDING_WHITESPACE: RuleCode =
    accepted_by_github("comment-without-preceding-whitespace", Severity::Warning);
pub const ESCAPED_SINGLE_QUOTE_IN_DOUBLE_QUOTED_SCALAR: RuleCode = accepted_by_github(
    "escaped-single-quote-in-double-quoted-scalar",
    Severity::Warning,
);
pub const FLOW_CONTENT_LINE_NOT_INDENTED: RuleCode =
    accepted_by_github("flow-content-line-not-indented", Severity::Warning);
pub const PLAIN_SCALAR_DASH_BEFORE_FLOW_INDICATOR: RuleCode =
    accepted_by_github("plain-scalar-dash-before-flow-indicator", Severity::Warning);
pub const TAG_SUFFIX_CHARACTER_OUTSIDE_THE_YAML_SPECIFICATION: RuleCode = accepted_by_github(
    "tag-suffix-character-outside-the-yaml-specification",
    Severity::Warning,
);
pub const TAG_HANDLE_DECLARED_IN_AN_EARLIER_DOCUMENT: RuleCode = accepted_by_github(
    "tag-handle-declared-in-an-earlier-document",
    Severity::Warning,
);
