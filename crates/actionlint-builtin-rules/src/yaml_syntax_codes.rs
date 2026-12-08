use actionlint_diagnostic::Severity;
use actionlint_rule_api::RuleCode;

const fn code(name: &'static str, default_severity: Severity) -> RuleCode {
    RuleCode {
        name,
        default_severity,
    }
}

pub const UNTERMINATED_QUOTED_SCALAR: RuleCode =
    code("unterminated-quoted-scalar", Severity::Error);
pub const INVALID_ESCAPE: RuleCode = code("invalid-escape", Severity::Error);
pub const TAB_IN_INDENTATION: RuleCode = code("tab-in-indentation", Severity::Error);
pub const UNEXPECTED_CHARACTER: RuleCode = code("unexpected-character", Severity::Error);
pub const MAPPING_VALUE_NOT_ALLOWED: RuleCode = code("mapping-value-not-allowed", Severity::Error);
pub const MAPPING_KEY_NOT_ALLOWED: RuleCode = code("mapping-key-not-allowed", Severity::Error);
pub const SEQUENCE_ENTRY_NOT_ALLOWED: RuleCode =
    code("sequence-entry-not-allowed", Severity::Error);
pub const UNTERMINATED_FLOW_COLLECTION: RuleCode =
    code("unterminated-flow-collection", Severity::Error);
pub const UNMATCHED_FLOW_COLLECTION_END: RuleCode =
    code("unmatched-flow-collection-end", Severity::Error);
pub const MISMATCHED_FLOW_COLLECTION_END: RuleCode =
    code("mismatched-flow-collection-end", Severity::Error);
pub const INVALID_BLOCK_SCALAR_HEADER: RuleCode =
    code("invalid-block-scalar-header", Severity::Error);
pub const INVALID_DIRECTIVE: RuleCode = code("invalid-directive", Severity::Error);
pub const EMPTY_ANCHOR_NAME: RuleCode = code("empty-anchor-name", Severity::Error);
pub const EMPTY_ALIAS_NAME: RuleCode = code("empty-alias-name", Severity::Error);
pub const INVALID_TAG: RuleCode = code("invalid-tag", Severity::Error);
pub const UNTERMINATED_VERBATIM_TAG: RuleCode = code("unterminated-verbatim-tag", Severity::Error);
pub const BAD_INDENTATION: RuleCode = code("bad-indentation", Severity::Error);
pub const MISSING_MAPPING_VALUE_INDICATOR: RuleCode =
    code("missing-mapping-value-indicator", Severity::Error);
pub const MISSING_SEQUENCE_ENTRY_INDICATOR: RuleCode =
    code("missing-sequence-entry-indicator", Severity::Error);
pub const MISSING_FLOW_ENTRY_SEPARATOR: RuleCode =
    code("missing-flow-entry-separator", Severity::Error);
pub const UNEXPECTED_TOKEN: RuleCode = code("unexpected-token", Severity::Error);
pub const CONTENT_AFTER_DOCUMENT_ROOT: RuleCode =
    code("content-after-document-root", Severity::Error);
pub const UNDEFINED_ALIAS: RuleCode = code("undefined-alias", Severity::Error);
pub const DUPLICATE_ANCHOR: RuleCode = code("duplicate-anchor", Severity::Warning);
pub const UNUSED_ANCHOR: RuleCode = code("unused-anchor", Severity::Information);
pub const ALIAS_WITH_PROPERTIES: RuleCode = code("alias-with-properties", Severity::Error);
pub const DUPLICATE_NODE_PROPERTY: RuleCode = code("duplicate-node-property", Severity::Error);
pub const DUPLICATE_YAML_DIRECTIVE: RuleCode = code("duplicate-yaml-directive", Severity::Error);
pub const UNSUPPORTED_YAML_VERSION: RuleCode = code("unsupported-yaml-version", Severity::Error);
pub const DIRECTIVE_WITHOUT_DOCUMENT_START: RuleCode =
    code("directive-without-document-start", Severity::Error);
pub const UNDEFINED_TAG_HANDLE: RuleCode = code("undefined-tag-handle", Severity::Error);
pub const DUPLICATE_TAG_DIRECTIVE: RuleCode = code("duplicate-tag-directive", Severity::Error);
pub const NESTING_DEPTH_LIMIT_EXCEEDED: RuleCode =
    code("nesting-depth-limit-exceeded", Severity::Error);
pub const NODE_COUNT_LIMIT_EXCEEDED: RuleCode = code("node-count-limit-exceeded", Severity::Error);
pub const UNKNOWN_DIRECTIVE: RuleCode = code("unknown-directive", Severity::Error);
pub const NON_SPECIFIC_TAG: RuleCode = code("non-specific-tag", Severity::Error);
pub const COLON_INSIDE_FLOW_PLAIN_SCALAR: RuleCode =
    code("colon-inside-flow-plain-scalar", Severity::Error);
pub const UNSUPPORTED_ANCHOR_NAME_CHARACTER: RuleCode =
    code("unsupported-anchor-name-character", Severity::Error);
pub const VALUE_INDICATOR_WITHOUT_KEY: RuleCode =
    code("value-indicator-without-key", Severity::Error);
pub const DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT: RuleCode =
    code("document-end-marker-before-any-document", Severity::Error);
pub const MISSING_DOCUMENT_START_MARKER: RuleCode =
    code("missing-document-start-marker", Severity::Error);
pub const COMMENT_WITHOUT_PRECEDING_WHITESPACE: RuleCode =
    code("comment-without-preceding-whitespace", Severity::Warning);
pub const ESCAPED_SINGLE_QUOTE_IN_DOUBLE_QUOTED_SCALAR: RuleCode = code(
    "escaped-single-quote-in-double-quoted-scalar",
    Severity::Warning,
);
pub const FLOW_CONTENT_LINE_NOT_INDENTED: RuleCode =
    code("flow-content-line-not-indented", Severity::Warning);
pub const PLAIN_SCALAR_DASH_BEFORE_FLOW_INDICATOR: RuleCode =
    code("plain-scalar-dash-before-flow-indicator", Severity::Warning);
pub const TAG_SUFFIX_CHARACTER_OUTSIDE_THE_YAML_SPECIFICATION: RuleCode = code(
    "tag-suffix-character-outside-the-yaml-specification",
    Severity::Warning,
);
pub const TAG_HANDLE_DECLARED_IN_AN_EARLIER_DOCUMENT: RuleCode = code(
    "tag-handle-declared-in-an-earlier-document",
    Severity::Warning,
);
