use crate::interface::RuleCode;
use actionlint_diagnostics::Severity;

pub const UNTERMINATED_QUOTED_SCALAR: RuleCode = RuleCode::load_error("unterminated-quoted-scalar");
pub const QUOTE_CLOSES_SCALAR_INSIDE_ITS_TEXT: RuleCode =
    RuleCode::load_error("quote-closes-scalar-inside-its-text");
pub const INVALID_ESCAPE: RuleCode = RuleCode::load_error("invalid-escape");
pub const TAB_IN_INDENTATION: RuleCode = RuleCode::load_error("tab-in-indentation");
pub const UNEXPECTED_CHARACTER: RuleCode = RuleCode::load_error("unexpected-character");
pub const MAPPING_VALUE_NOT_ALLOWED: RuleCode = RuleCode::load_error("mapping-value-not-allowed");
pub const MAPPING_KEY_NOT_ALLOWED: RuleCode = RuleCode::load_error("mapping-key-not-allowed");
pub const SEQUENCE_ENTRY_NOT_ALLOWED: RuleCode = RuleCode::load_error("sequence-entry-not-allowed");
pub const UNTERMINATED_FLOW_COLLECTION: RuleCode =
    RuleCode::load_error("unterminated-flow-collection");
pub const UNMATCHED_FLOW_COLLECTION_END: RuleCode =
    RuleCode::load_error("unmatched-flow-collection-end");
pub const MISMATCHED_FLOW_COLLECTION_END: RuleCode =
    RuleCode::load_error("mismatched-flow-collection-end");
pub const INVALID_BLOCK_SCALAR_HEADER: RuleCode =
    RuleCode::load_error("invalid-block-scalar-header");
pub const INVALID_DIRECTIVE: RuleCode = RuleCode::load_error("invalid-directive");
pub const EMPTY_ANCHOR_NAME: RuleCode = RuleCode::load_error("empty-anchor-name");
pub const EMPTY_ALIAS_NAME: RuleCode = RuleCode::load_error("empty-alias-name");
pub const INVALID_TAG: RuleCode = RuleCode::load_error("invalid-tag");
pub const UNTERMINATED_VERBATIM_TAG: RuleCode = RuleCode::load_error("unterminated-verbatim-tag");
pub const BAD_INDENTATION: RuleCode = RuleCode::load_error("bad-indentation");
pub const MISSING_MAPPING_VALUE_INDICATOR: RuleCode =
    RuleCode::load_error("missing-mapping-value-indicator");
pub const MISSING_SEQUENCE_ENTRY_INDICATOR: RuleCode =
    RuleCode::load_error("missing-sequence-entry-indicator");
pub const MISSING_FLOW_ENTRY_SEPARATOR: RuleCode =
    RuleCode::load_error("missing-flow-entry-separator");
pub const UNEXPECTED_TOKEN: RuleCode = RuleCode::load_error("unexpected-token");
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
    RuleCode::load_error("content-after-document-root");
pub const UNDEFINED_ALIAS: RuleCode = RuleCode::load_error("undefined-alias");
pub const DUPLICATE_ANCHOR: RuleCode = RuleCode::new("duplicate-anchor", Severity::Warning);
pub const UNUSED_ANCHOR: RuleCode = RuleCode::new("unused-anchor", Severity::Information);
pub const ALIAS_WITH_PROPERTIES: RuleCode = RuleCode::load_error("alias-with-properties");
pub const DUPLICATE_NODE_PROPERTY: RuleCode = RuleCode::load_error("duplicate-node-property");
pub const DUPLICATE_YAML_DIRECTIVE: RuleCode = RuleCode::load_error("duplicate-yaml-directive");
pub const UNSUPPORTED_YAML_VERSION: RuleCode = RuleCode::load_error("unsupported-yaml-version");
pub const DIRECTIVE_WITHOUT_DOCUMENT_START: RuleCode =
    RuleCode::load_error("directive-without-document-start");
pub const UNDEFINED_TAG_HANDLE: RuleCode = RuleCode::load_error("undefined-tag-handle");
pub const DUPLICATE_TAG_DIRECTIVE: RuleCode = RuleCode::load_error("duplicate-tag-directive");
pub const NESTING_DEPTH_LIMIT_EXCEEDED: RuleCode =
    RuleCode::new("nesting-depth-limit-exceeded", Severity::Error);
pub const NODE_COUNT_LIMIT_EXCEEDED: RuleCode =
    RuleCode::new("node-count-limit-exceeded", Severity::Error);
pub const UNKNOWN_DIRECTIVE: RuleCode = RuleCode::load_error("unknown-directive");
/// An action manifest with a bare `!` tag fails the step that uses the action.
///
/// ```yaml
/// name: ! probe
/// ```
///
/// The step failed with "Unexpected type '' encountered while reading 'action manifest root'". A
/// workflow file with the same tag ran.
pub const NON_SPECIFIC_TAG: RuleCode = RuleCode::load_error("non-specific-tag");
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
    RuleCode::load_error("colon-inside-flow-plain-scalar");
pub const UNSUPPORTED_ANCHOR_NAME_CHARACTER: RuleCode =
    RuleCode::load_error("unsupported-anchor-name-character");
pub const VALUE_INDICATOR_WITHOUT_KEY: RuleCode =
    RuleCode::load_error("value-indicator-without-key");
pub const DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT: RuleCode =
    RuleCode::load_error("document-end-marker-before-any-document");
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
    RuleCode::load_error("missing-document-start-marker");
pub const COMMENT_WITHOUT_PRECEDING_WHITESPACE: RuleCode =
    RuleCode::new("comment-without-preceding-whitespace", Severity::Warning);
pub const ESCAPED_SINGLE_QUOTE_IN_DOUBLE_QUOTED_SCALAR: RuleCode = RuleCode::new(
    "escaped-single-quote-in-double-quoted-scalar",
    Severity::Warning,
);
pub const FLOW_CONTENT_LINE_NOT_INDENTED: RuleCode =
    RuleCode::new("flow-content-line-not-indented", Severity::Warning);
pub const PLAIN_SCALAR_DASH_BEFORE_FLOW_INDICATOR: RuleCode =
    RuleCode::new("plain-scalar-dash-before-flow-indicator", Severity::Warning);
pub const TAG_SUFFIX_CHARACTER_OUTSIDE_THE_YAML_SPECIFICATION: RuleCode = RuleCode::new(
    "tag-suffix-character-outside-the-yaml-specification",
    Severity::Warning,
);
pub const TAG_HANDLE_DECLARED_IN_AN_EARLIER_DOCUMENT: RuleCode = RuleCode::new(
    "tag-handle-declared-in-an-earlier-document",
    Severity::Warning,
);
