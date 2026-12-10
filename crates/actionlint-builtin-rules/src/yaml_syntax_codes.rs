use crate::github_probe_runs;
use crate::pinned_sources;
use actionlint_diagnostic::Severity;
use actionlint_rule_api::{GithubProbeMeasurement, GithubRunEffect, RuleCode, RunEffectEvidence};

const WORKFLOW_YAML_PARSER: RunEffectEvidence = pinned_sources::actions_runner_line(
    "src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs",
    27,
);

const ACTION_MANIFEST_YAML_PARSER: RunEffectEvidence = pinned_sources::actions_runner_line(
    "src/Sdk/DTPipelines/Pipelines/ObjectTemplating/YamlObjectReader.cs",
    22,
);

const fn rejected_by_github(name: &'static str, evidence: RunEffectEvidence) -> RuleCode {
    RuleCode {
        name,
        default_severity: Severity::Error,
        reported_text_tags: &[],
        effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(evidence),
    }
}

const fn measured_on_github(measurements: &'static [GithubProbeMeasurement]) -> RunEffectEvidence {
    RunEffectEvidence::MeasuredOnGithub { measurements }
}

const fn stops_the_linter(name: &'static str) -> RuleCode {
    RuleCode {
        name,
        default_severity: Severity::Error,
        reported_text_tags: &[],
        effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
    }
}

const fn accepted_by_github(name: &'static str, default_severity: Severity) -> RuleCode {
    RuleCode {
        name,
        default_severity,
        reported_text_tags: &[],
        effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
    }
}

pub const UNTERMINATED_QUOTED_SCALAR: RuleCode =
    rejected_by_github("unterminated-quoted-scalar", WORKFLOW_YAML_PARSER);
pub const INVALID_ESCAPE: RuleCode = rejected_by_github(
    "invalid-escape",
    measured_on_github(&[github_probe_runs::ESCAPED_SLASH_IN_DOUBLE_QUOTES_PROBE]),
);
pub const TAB_IN_INDENTATION: RuleCode = rejected_by_github(
    "tab-in-indentation",
    measured_on_github(&[
        github_probe_runs::TAB_BEFORE_COMMENT_LINE_PROBE,
        github_probe_runs::TAB_AFTER_SEQUENCE_DASH_PROBE,
    ]),
);
pub const UNEXPECTED_CHARACTER: RuleCode =
    rejected_by_github("unexpected-character", WORKFLOW_YAML_PARSER);
pub const MAPPING_VALUE_NOT_ALLOWED: RuleCode =
    rejected_by_github("mapping-value-not-allowed", WORKFLOW_YAML_PARSER);
pub const MAPPING_KEY_NOT_ALLOWED: RuleCode =
    rejected_by_github("mapping-key-not-allowed", WORKFLOW_YAML_PARSER);
pub const SEQUENCE_ENTRY_NOT_ALLOWED: RuleCode =
    rejected_by_github("sequence-entry-not-allowed", WORKFLOW_YAML_PARSER);
pub const UNTERMINATED_FLOW_COLLECTION: RuleCode =
    rejected_by_github("unterminated-flow-collection", WORKFLOW_YAML_PARSER);
pub const UNMATCHED_FLOW_COLLECTION_END: RuleCode =
    rejected_by_github("unmatched-flow-collection-end", WORKFLOW_YAML_PARSER);
pub const MISMATCHED_FLOW_COLLECTION_END: RuleCode =
    rejected_by_github("mismatched-flow-collection-end", WORKFLOW_YAML_PARSER);
pub const INVALID_BLOCK_SCALAR_HEADER: RuleCode = rejected_by_github(
    "invalid-block-scalar-header",
    measured_on_github(&[github_probe_runs::BLOCK_SCALAR_INDENTATION_ZERO_PROBE]),
);
pub const INVALID_DIRECTIVE: RuleCode =
    rejected_by_github("invalid-directive", WORKFLOW_YAML_PARSER);
pub const EMPTY_ANCHOR_NAME: RuleCode =
    rejected_by_github("empty-anchor-name", WORKFLOW_YAML_PARSER);
pub const EMPTY_ALIAS_NAME: RuleCode = rejected_by_github("empty-alias-name", WORKFLOW_YAML_PARSER);
pub const INVALID_TAG: RuleCode = rejected_by_github("invalid-tag", WORKFLOW_YAML_PARSER);
pub const UNTERMINATED_VERBATIM_TAG: RuleCode =
    rejected_by_github("unterminated-verbatim-tag", WORKFLOW_YAML_PARSER);
pub const BAD_INDENTATION: RuleCode = rejected_by_github("bad-indentation", WORKFLOW_YAML_PARSER);
pub const MISSING_MAPPING_VALUE_INDICATOR: RuleCode =
    rejected_by_github("missing-mapping-value-indicator", WORKFLOW_YAML_PARSER);
pub const MISSING_SEQUENCE_ENTRY_INDICATOR: RuleCode =
    rejected_by_github("missing-sequence-entry-indicator", WORKFLOW_YAML_PARSER);
pub const MISSING_FLOW_ENTRY_SEPARATOR: RuleCode = rejected_by_github(
    "missing-flow-entry-separator",
    measured_on_github(&[
        github_probe_runs::QUESTION_MARK_IN_FLOW_PLAIN_SCALAR_PROBE,
        github_probe_runs::FLOW_IMPLICIT_KEY_SPANNING_LINES_PROBE,
    ]),
);
pub const UNEXPECTED_TOKEN: RuleCode = rejected_by_github("unexpected-token", WORKFLOW_YAML_PARSER);
pub const CONTENT_AFTER_DOCUMENT_ROOT: RuleCode =
    rejected_by_github("content-after-document-root", WORKFLOW_YAML_PARSER);
pub const UNDEFINED_ALIAS: RuleCode = rejected_by_github(
    "undefined-alias",
    measured_on_github(&[github_probe_runs::UNDEFINED_ALIAS_PROBE]),
);
pub const DUPLICATE_ANCHOR: RuleCode = accepted_by_github("duplicate-anchor", Severity::Warning);
pub const UNUSED_ANCHOR: RuleCode = accepted_by_github("unused-anchor", Severity::Information);
pub const ALIAS_WITH_PROPERTIES: RuleCode =
    rejected_by_github("alias-with-properties", WORKFLOW_YAML_PARSER);
pub const DUPLICATE_NODE_PROPERTY: RuleCode =
    rejected_by_github("duplicate-node-property", WORKFLOW_YAML_PARSER);
pub const DUPLICATE_YAML_DIRECTIVE: RuleCode =
    rejected_by_github("duplicate-yaml-directive", WORKFLOW_YAML_PARSER);
pub const UNSUPPORTED_YAML_VERSION: RuleCode = rejected_by_github(
    "unsupported-yaml-version",
    measured_on_github(&[github_probe_runs::YAML_VERSION_1_2_DIRECTIVE_PROBE]),
);
pub const DIRECTIVE_WITHOUT_DOCUMENT_START: RuleCode =
    rejected_by_github("directive-without-document-start", WORKFLOW_YAML_PARSER);
pub const UNDEFINED_TAG_HANDLE: RuleCode =
    rejected_by_github("undefined-tag-handle", WORKFLOW_YAML_PARSER);
pub const DUPLICATE_TAG_DIRECTIVE: RuleCode =
    rejected_by_github("duplicate-tag-directive", WORKFLOW_YAML_PARSER);
pub const NESTING_DEPTH_LIMIT_EXCEEDED: RuleCode = stops_the_linter("nesting-depth-limit-exceeded");
pub const NODE_COUNT_LIMIT_EXCEEDED: RuleCode = stops_the_linter("node-count-limit-exceeded");
pub const UNKNOWN_DIRECTIVE: RuleCode = rejected_by_github(
    "unknown-directive",
    measured_on_github(&[github_probe_runs::UNKNOWN_DIRECTIVE_PROBE]),
);
pub const NON_SPECIFIC_TAG: RuleCode =
    rejected_by_github("non-specific-tag", ACTION_MANIFEST_YAML_PARSER);
pub const COLON_INSIDE_FLOW_PLAIN_SCALAR: RuleCode = rejected_by_github(
    "colon-inside-flow-plain-scalar",
    ACTION_MANIFEST_YAML_PARSER,
);
pub const UNSUPPORTED_ANCHOR_NAME_CHARACTER: RuleCode = rejected_by_github(
    "unsupported-anchor-name-character",
    measured_on_github(&[
        github_probe_runs::ANCHOR_NAME_WITH_DOT_PROBE,
        github_probe_runs::ANCHOR_NAME_WITH_PLUS_PROBE,
    ]),
);
pub const VALUE_INDICATOR_WITHOUT_KEY: RuleCode = rejected_by_github(
    "value-indicator-without-key",
    measured_on_github(&[github_probe_runs::COLON_AT_FLOW_PLAIN_SCALAR_START_PROBE]),
);
pub const DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT: RuleCode = rejected_by_github(
    "document-end-marker-before-any-document",
    measured_on_github(&[github_probe_runs::LEADING_DOCUMENT_END_MARKER_PROBE]),
);
pub const MISSING_DOCUMENT_START_MARKER: RuleCode =
    rejected_by_github("missing-document-start-marker", WORKFLOW_YAML_PARSER);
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
