use crate::interface::RuleCode;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Severity;

const fn github_rejects(name: &'static str) -> RuleCode {
    RuleCode::new(name, Severity::Error).github_rejects(GithubRejection::WhenGithubLoadsTheFile)
}

const fn fails_action_step(name: &'static str) -> RuleCode {
    RuleCode::new(name, Severity::Error).github_rejects(GithubRejection::WhenGithubLoadsTheFile)
}

const fn stops_linter(name: &'static str) -> RuleCode {
    RuleCode::new(name, Severity::Error)
}

const fn github_accepts(name: &'static str, default_severity: Severity) -> RuleCode {
    RuleCode::new(name, default_severity)
}

pub const UNTERMINATED_QUOTED_SCALAR: RuleCode = github_rejects("unterminated-quoted-scalar");
pub const QUOTE_CLOSES_SCALAR_INSIDE_ITS_TEXT: RuleCode =
    github_rejects("quote-closes-scalar-inside-its-text");
pub const INVALID_ESCAPE: RuleCode = github_rejects("invalid-escape");
pub const TAB_IN_INDENTATION: RuleCode = github_rejects("tab-in-indentation");
pub const UNEXPECTED_CHARACTER: RuleCode = github_rejects("unexpected-character");
pub const MAPPING_VALUE_NOT_ALLOWED: RuleCode = github_rejects("mapping-value-not-allowed");
pub const MAPPING_KEY_NOT_ALLOWED: RuleCode = github_rejects("mapping-key-not-allowed");
pub const SEQUENCE_ENTRY_NOT_ALLOWED: RuleCode = github_rejects("sequence-entry-not-allowed");
pub const UNTERMINATED_FLOW_COLLECTION: RuleCode = github_rejects("unterminated-flow-collection");
pub const UNMATCHED_FLOW_COLLECTION_END: RuleCode = github_rejects("unmatched-flow-collection-end");
pub const MISMATCHED_FLOW_COLLECTION_END: RuleCode =
    github_rejects("mismatched-flow-collection-end");
pub const INVALID_BLOCK_SCALAR_HEADER: RuleCode = github_rejects("invalid-block-scalar-header");
pub const INVALID_DIRECTIVE: RuleCode = github_rejects("invalid-directive");
pub const EMPTY_ANCHOR_NAME: RuleCode = github_rejects("empty-anchor-name");
pub const EMPTY_ALIAS_NAME: RuleCode = github_rejects("empty-alias-name");
pub const INVALID_TAG: RuleCode = github_rejects("invalid-tag");
pub const UNTERMINATED_VERBATIM_TAG: RuleCode = github_rejects("unterminated-verbatim-tag");
pub const BAD_INDENTATION: RuleCode = github_rejects("bad-indentation");
pub const MISSING_MAPPING_VALUE_INDICATOR: RuleCode =
    github_rejects("missing-mapping-value-indicator");
pub const MISSING_SEQUENCE_ENTRY_INDICATOR: RuleCode =
    github_rejects("missing-sequence-entry-indicator");
pub const MISSING_FLOW_ENTRY_SEPARATOR: RuleCode = github_rejects("missing-flow-entry-separator");
pub const UNEXPECTED_TOKEN: RuleCode = github_rejects("unexpected-token");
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
pub const CONTENT_AFTER_DOCUMENT_ROOT: RuleCode = fails_action_step("content-after-document-root");
pub const UNDEFINED_ALIAS: RuleCode = github_rejects("undefined-alias");
pub const DUPLICATE_ANCHOR: RuleCode = github_accepts("duplicate-anchor", Severity::Warning);
pub const UNUSED_ANCHOR: RuleCode = github_accepts("unused-anchor", Severity::Information);
pub const ALIAS_WITH_PROPERTIES: RuleCode = github_rejects("alias-with-properties");
pub const DUPLICATE_NODE_PROPERTY: RuleCode = github_rejects("duplicate-node-property");
pub const DUPLICATE_YAML_DIRECTIVE: RuleCode = github_rejects("duplicate-yaml-directive");
pub const UNSUPPORTED_YAML_VERSION: RuleCode = github_rejects("unsupported-yaml-version");
pub const DIRECTIVE_WITHOUT_DOCUMENT_START: RuleCode =
    github_rejects("directive-without-document-start");
pub const UNDEFINED_TAG_HANDLE: RuleCode = github_rejects("undefined-tag-handle");
pub const DUPLICATE_TAG_DIRECTIVE: RuleCode = github_rejects("duplicate-tag-directive");
pub const NESTING_DEPTH_LIMIT_EXCEEDED: RuleCode = stops_linter("nesting-depth-limit-exceeded");
pub const NODE_COUNT_LIMIT_EXCEEDED: RuleCode = stops_linter("node-count-limit-exceeded");
pub const UNKNOWN_DIRECTIVE: RuleCode = github_rejects("unknown-directive");
/// An action manifest with a bare `!` tag fails the step that uses the action.
///
/// ```yaml
/// name: ! probe
/// ```
///
/// The step failed with "Unexpected type '' encountered while reading 'action manifest root'". A
/// workflow file with the same tag ran.
pub const NON_SPECIFIC_TAG: RuleCode = fails_action_step("non-specific-tag");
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
    fails_action_step("colon-inside-flow-plain-scalar");
pub const UNSUPPORTED_ANCHOR_NAME_CHARACTER: RuleCode =
    github_rejects("unsupported-anchor-name-character");
pub const VALUE_INDICATOR_WITHOUT_KEY: RuleCode = github_rejects("value-indicator-without-key");
pub const DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT: RuleCode =
    github_rejects("document-end-marker-before-any-document");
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
    fails_action_step("missing-document-start-marker");
pub const COMMENT_WITHOUT_PRECEDING_WHITESPACE: RuleCode =
    github_accepts("comment-without-preceding-whitespace", Severity::Warning);
pub const ESCAPED_SINGLE_QUOTE_IN_DOUBLE_QUOTED_SCALAR: RuleCode = github_accepts(
    "escaped-single-quote-in-double-quoted-scalar",
    Severity::Warning,
);
pub const FLOW_CONTENT_LINE_NOT_INDENTED: RuleCode =
    github_accepts("flow-content-line-not-indented", Severity::Warning);
pub const PLAIN_SCALAR_DASH_BEFORE_FLOW_INDICATOR: RuleCode =
    github_accepts("plain-scalar-dash-before-flow-indicator", Severity::Warning);
pub const TAG_SUFFIX_CHARACTER_OUTSIDE_THE_YAML_SPECIFICATION: RuleCode = github_accepts(
    "tag-suffix-character-outside-the-yaml-specification",
    Severity::Warning,
);
pub const TAG_HANDLE_DECLARED_IN_AN_EARLIER_DOCUMENT: RuleCode = github_accepts(
    "tag-handle-declared-in-an-earlier-document",
    Severity::Warning,
);
