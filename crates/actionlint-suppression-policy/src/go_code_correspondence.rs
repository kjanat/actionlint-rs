use actionlint_rule_api::RuleDeclaration;

use crate::directives::RuleCheck;
use crate::go_rule_correspondence::CorrespondingCheck;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GoCodeCorrespondence {
    pub go_rule: &'static str,
    pub go_code: &'static str,
    pub checks: &'static [CorrespondingCheck],
}

const fn one_code(rule: &'static str, code: &'static str) -> CorrespondingCheck {
    CorrespondingCheck::OneCode { rule, code }
}

const fn go_code(
    go_rule: &'static str,
    go_code: &'static str,
    checks: &'static [CorrespondingCheck],
) -> GoCodeCorrespondence {
    GoCodeCorrespondence {
        go_rule,
        go_code,
        checks,
    }
}

/// Go reports `metadata-parse` for an action manifest that its YAML parser, its decoder or its
/// alias admission rejects. These are the codes for a YAML document that does not load, a value
/// of the wrong type, a repeated key and an anchor or alias in an action manifest.
///
/// - [`metadata.go`, lines 207 to 227][parse-action-metadata]
/// - [`definition.go`, lines 26 to 42][inspect-definition]
///
/// [parse-action-metadata]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/actionmeta/metadata.go#L207-L227
/// [inspect-definition]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/actionmeta/definition.go#L26-L42
const METADATA_PARSE_CHECKS: &[CorrespondingCheck] = &[
    one_code("syntax-check", "unterminated-quoted-scalar"),
    one_code("syntax-check", "quote-closes-scalar-inside-its-text"),
    one_code("syntax-check", "invalid-escape"),
    one_code("syntax-check", "tab-in-indentation"),
    one_code("syntax-check", "unexpected-character"),
    one_code("syntax-check", "mapping-value-not-allowed"),
    one_code("syntax-check", "mapping-key-not-allowed"),
    one_code("syntax-check", "sequence-entry-not-allowed"),
    one_code("syntax-check", "unterminated-flow-collection"),
    one_code("syntax-check", "unmatched-flow-collection-end"),
    one_code("syntax-check", "mismatched-flow-collection-end"),
    one_code("syntax-check", "invalid-block-scalar-header"),
    one_code("syntax-check", "invalid-directive"),
    one_code("syntax-check", "empty-anchor-name"),
    one_code("syntax-check", "empty-alias-name"),
    one_code("syntax-check", "invalid-tag"),
    one_code("syntax-check", "unterminated-verbatim-tag"),
    one_code("syntax-check", "bad-indentation"),
    one_code("syntax-check", "missing-mapping-value-indicator"),
    one_code("syntax-check", "missing-sequence-entry-indicator"),
    one_code("syntax-check", "missing-flow-entry-separator"),
    one_code("syntax-check", "unexpected-token"),
    one_code("syntax-check", "content-after-document-root"),
    one_code("syntax-check", "undefined-alias"),
    one_code("syntax-check", "alias-with-properties"),
    one_code("syntax-check", "duplicate-node-property"),
    one_code("syntax-check", "duplicate-yaml-directive"),
    one_code("syntax-check", "unsupported-yaml-version"),
    one_code("syntax-check", "directive-without-document-start"),
    one_code("syntax-check", "undefined-tag-handle"),
    one_code("syntax-check", "duplicate-tag-directive"),
    one_code("syntax-check", "nesting-depth-limit-exceeded"),
    one_code("syntax-check", "node-count-limit-exceeded"),
    one_code("syntax-check", "unknown-directive"),
    one_code("syntax-check", "non-specific-tag"),
    one_code("syntax-check", "colon-inside-flow-plain-scalar"),
    one_code("syntax-check", "unsupported-anchor-name-character"),
    one_code("syntax-check", "value-indicator-without-key"),
    one_code("syntax-check", "document-end-marker-before-any-document"),
    one_code("syntax-check", "missing-document-start-marker"),
    one_code("syntax-check", "invalid-scalar-tag"),
    one_code("syntax-check", "wrong-value-shape"),
    one_code("syntax-check", "duplicate-key"),
    one_code("syntax-check", "file-dialect-violation"),
];

/// Each entry lists the codes of this implementation that report what the Go rule reported under
/// its diagnostic code, from the `rust` column of the rows of
/// `crates/actionlint-conformance-testing/go_diagnostic_inventory.json`.
pub const GO_CODE_CORRESPONDENCES: &[GoCodeCorrespondence] = &[
    go_code(
        "action-branding",
        "invalid-branding-color",
        &[one_code("syntax-check", "disallowed-value")],
    ),
    go_code(
        "action-branding",
        "invalid-branding-icon",
        &[one_code("action-branding", "unknown-branding-icon")],
    ),
    go_code(
        "action-metadata-read",
        "metadata-read",
        &[
            one_code("unreadable-local-file", "local-action-unreadable"),
            one_code("unreadable-local-file", "local-workflow-unreadable"),
        ],
    ),
    go_code(
        "action-runtime",
        "runtime-deprecated",
        &[one_code("action-runtime", "runtime-replaced-by-node24")],
    ),
    go_code(
        "action-runtime",
        "runtime-unsupported",
        &[one_code("syntax-check", "disallowed-value")],
    ),
    go_code(
        "case-insensitive-conditions",
        "case-insensitive-conditions",
        &[one_code(
            "case-insensitive-conditions",
            "case-insensitive-identity-comparison",
        )],
    ),
    go_code(
        "coercion",
        "coercion",
        &[
            one_code("coercion", "argument-converted-to-string"),
            one_code("coercion", "comparison-relies-on-coercion"),
        ],
    ),
    go_code(
        "collection-comparison",
        "collection-comparison",
        &[one_code(
            "collection-comparison",
            "collection-identity-comparison",
        )],
    ),
    go_code(
        "context-availability",
        "expression-context",
        &[
            one_code("context-availability", "unavailable-context"),
            one_code("expression-reference", "unknown-variable"),
        ],
    ),
    go_code(
        "deprecated-input",
        "deprecated-input",
        &[one_code("deprecated-input", "deprecated-input-supplied")],
    ),
    go_code(
        "event-payload",
        "unknown-property",
        &[one_code(
            "expression-reference",
            "undocumented-event-property",
        )],
    ),
    go_code(
        "expression-call",
        "expression-call",
        &[
            one_code("context-availability", "unavailable-function"),
            one_code("expression-call", "argument-count"),
            one_code("expression-reference", "unknown-function"),
        ],
    ),
    go_code(
        "expression-call",
        "format-placeholder",
        &[one_code("expression-call", "unused-format-argument")],
    ),
    go_code(
        "expression-reference",
        "expression-reference",
        &[one_code("expression-reference", "unknown-variable")],
    ),
    go_code(
        "expression-reference",
        "unknown-config-variable",
        &[one_code(
            "expression-reference",
            "unknown-configuration-variable",
        )],
    ),
    go_code(
        "expression-syntax",
        "expression-syntax",
        &[one_code("expression-syntax", "invalid-syntax")],
    ),
    go_code(
        "expression-syntax",
        "invalid-syntax",
        &[one_code("syntax-check", "invalid-template")],
    ),
    go_code(
        "expression-type",
        "operand-type",
        &[one_code("expression-type", "argument-type")],
    ),
    go_code(
        "id",
        "duplicate-step-id",
        &[one_code("step-id", "duplicate-step-id")],
    ),
    go_code(
        "id",
        "invalid-input-id",
        &[one_code("action-input-id", "invalid-action-input-id")],
    ),
    go_code(
        "id",
        "invalid-output-id",
        &[one_code("action-output-id", "invalid-action-output-id")],
    ),
    go_code(
        "id",
        "invalid-step-id",
        &[one_code("step-id", "invalid-step-id")],
    ),
    go_code(
        "invalid-action-reference",
        "invalid-reference",
        &[
            one_code("syntax-check", "invalid-uses-reference"),
            one_code("uses-reference", "character-not-allowed-in-docker-image"),
            one_code("uses-reference", "empty-docker-image-tag"),
        ],
    ),
    go_code(
        "invalid-dockerfile",
        "invalid-dockerfile",
        &[one_code(
            "syntax-check",
            "container-image-without-docker-prefix",
        )],
    ),
    go_code(
        "join-literal",
        "join-literal",
        &[one_code("join-literal", "join-of-string-literal")],
    ),
    go_code(
        "missing-file",
        "missing-file",
        &[
            one_code("missing-file", "execution-file-is-unbuilt-output"),
            one_code("missing-file", "execution-file-missing"),
        ],
    ),
    go_code(
        "misspelled-action-metadata-key",
        "misspelled-action-metadata-key",
        &[
            one_code(
                "misspelled-action-metadata-key",
                "key-one-edit-from-documented-key",
            ),
            one_code("syntax-check", "extra-key"),
        ],
    ),
    go_code(
        "mixed-type-comparisons",
        "mixed-type-comparisons",
        &[one_code(
            "mixed-type-comparisons",
            "string-compared-with-number-or-boolean",
        )],
    ),
    go_code(
        "remote-resolution",
        "pin-available",
        &[
            one_code("unpinned-reference", "action-not-pinned-to-commit"),
            one_code(
                "unpinned-reference",
                "reusable-workflow-not-pinned-to-commit",
            ),
        ],
    ),
    go_code(
        "required-input",
        "required-input",
        &[one_code("required-input", "required-input-not-supplied")],
    ),
    go_code(
        "script-interpolation",
        "unknown-script-value",
        &[one_code(
            "script-interpolation",
            "scalar-pasted-into-script-text",
        )],
    ),
    go_code(
        "shell-name",
        "invalid-option-value",
        &[one_code("shell-name", "invalid-shell-option-value")],
    ),
    go_code(
        "shell-name",
        "missing-option-argument",
        &[one_code("shell-name", "missing-shell-option-value")],
    ),
    go_code(
        "shell-name",
        "missing-shell",
        &[one_code("syntax-check", "missing-required-key")],
    ),
    go_code(
        "shell-name",
        "option-order",
        &[one_code(
            "shell-name",
            "long-shell-option-after-short-option",
        )],
    ),
    go_code(
        "shell-name",
        "unknown-option",
        &[one_code("shell-name", "unknown-shell-option")],
    ),
    go_code(
        "step-local-env-reference",
        "step-local-env-reference",
        &[one_code(
            "step-local-env-reference",
            "env-declared-only-by-an-earlier-step",
        )],
    ),
    go_code(
        "string-conditions",
        "string-conditions",
        &[one_code("string-conditions", "bare-string-condition")],
    ),
    go_code(
        "swapped-startswith-endswith-arguments",
        "swapped-startswith-endswith-arguments",
        &[one_code(
            "swapped-startswith-endswith-arguments",
            "literal-searched-for-computed-affix",
        )],
    ),
    go_code(
        "syntax-check",
        "alias",
        &[
            one_code("syntax-check", "invalid-template"),
            one_code("syntax-check", "unsupported-anchor-name-character"),
            one_code("syntax-check", "unused-anchor"),
        ],
    ),
    go_code(
        "syntax-check",
        "conflicting-keys",
        &[
            one_code("concurrency-group", "queue-maximum-with-cancel-in-progress"),
            one_code("syntax-check", "ambiguous-step-kind"),
        ],
    ),
    go_code(
        "syntax-check",
        "conflicting-step-kind",
        &[one_code("syntax-check", "ambiguous-step-kind")],
    ),
    go_code(
        "syntax-check",
        "duplicate-field",
        &[one_code("syntax-check", "duplicate-key")],
    ),
    go_code(
        "syntax-check",
        "duplicate-key",
        &[one_code("syntax-check", "inserted-key-repeats-a-key")],
    ),
    go_code(
        "syntax-check",
        "empty-value",
        &[
            one_code("inserted-mapping", "empty-key-in-inserted-mapping"),
            one_code("syntax-check", "empty-string"),
            one_code("syntax-check", "no-yaml-document"),
            one_code("syntax-check", "wrong-value-shape"),
        ],
    ),
    go_code(
        "syntax-check",
        "expression-forbidden",
        &[one_code("syntax-check", "expression-not-allowed")],
    ),
    go_code(
        "syntax-check",
        "expression-form",
        &[one_code("syntax-check", "wrong-value-shape")],
    ),
    go_code(
        "syntax-check",
        "invalid-field-type",
        &[
            one_code("expression-type", "result-type"),
            one_code("syntax-check", "empty-string"),
            one_code("syntax-check", "wrong-value-shape"),
        ],
    ),
    go_code(
        "syntax-check",
        "invalid-step",
        &[one_code("syntax-check", "wrong-value-shape")],
    ),
    go_code(
        "syntax-check",
        "invalid-value",
        &[
            one_code("numeric-values", "max-parallel-out-of-range"),
            one_code("parallel-steps", "wait-all-set-to-false"),
            one_code("syntax-check", "disallowed-value"),
        ],
    ),
    go_code(
        "syntax-check",
        "merge-key",
        &[one_code("syntax-check", "file-dialect-violation")],
    ),
    go_code(
        "syntax-check",
        "metadata-empty",
        &[one_code("syntax-check", "no-yaml-document")],
    ),
    go_code("syntax-check", "metadata-parse", METADATA_PARSE_CHECKS),
    go_code(
        "syntax-check",
        "missing-field",
        &[
            one_code("action-lifecycle-condition", "post-if-without-post"),
            one_code("action-lifecycle-condition", "pre-if-without-pre"),
            one_code(
                "composite-action-output-value",
                "composite-output-without-value",
            ),
            one_code("syntax-check", "missing-required-key"),
        ],
    ),
    go_code(
        "syntax-check",
        "missing-key",
        &[
            one_code("container-image", "container-without-image"),
            one_code("credentials", "incomplete-registry-credentials"),
            one_code("empty-defaults", "defaults-without-setting"),
            one_code("syntax-check", "missing-one-of-keys"),
            one_code("syntax-check", "missing-required-key"),
        ],
    ),
    go_code(
        "syntax-check",
        "missing-step-kind",
        &[one_code("syntax-check", "missing-one-of-keys")],
    ),
    go_code(
        "syntax-check",
        "multiple-documents",
        &[one_code("syntax-check", "additional-yaml-document")],
    ),
    go_code(
        "syntax-check",
        "nesting-depth",
        &[one_code("syntax-check", "template-limit-exceeded")],
    ),
    go_code(
        "syntax-check",
        "tag-value",
        &[one_code("syntax-check", "invalid-scalar-tag")],
    ),
    go_code(
        "syntax-check",
        "type-mismatch",
        &[
            one_code("syntax-check", "disallowed-value"),
            one_code("syntax-check", "invalid-template"),
            one_code("syntax-check", "wrong-value-shape"),
        ],
    ),
    go_code(
        "syntax-check",
        "unexpected-field",
        &[one_code("syntax-check", "unknown-key")],
    ),
    go_code(
        "syntax-check",
        "unknown-key",
        &[one_code("syntax-check", "extra-key")],
    ),
    go_code(
        "syntax-check",
        "unknown-tag",
        &[one_code("syntax-check", "invalid-scalar-tag")],
    ),
    go_code(
        "syntax-check",
        "yaml",
        &[
            one_code("syntax-check", "duplicate-key"),
            one_code("syntax-check", "missing-flow-entry-separator"),
            one_code("syntax-check", "template-limit-exceeded"),
            one_code("syntax-check", "undefined-alias"),
            one_code("syntax-check", "wrong-value-shape"),
        ],
    ),
    go_code(
        "syntax-check",
        "yaml-alias",
        &[one_code("syntax-check", "file-dialect-violation")],
    ),
    go_code(
        "syntax-check",
        "yaml-anchor",
        &[one_code("syntax-check", "file-dialect-violation")],
    ),
    go_code(
        "syntax-check",
        "yaml-tag",
        &[
            one_code("syntax-check", "invalid-scalar-tag"),
            one_code("syntax-check", "non-specific-tag"),
        ],
    ),
    go_code(
        "unknown-input",
        "unknown-input",
        &[one_code("unknown-input", "input-not-declared-by-action")],
    ),
    go_code(
        "workflow-call",
        "reusable-workflow",
        &[one_code(
            "uses-reference",
            "step-uses-names-a-workflow-file",
        )],
    ),
];

pub fn go_code_correspondence(
    go_rule: &str,
    go_code: &str,
) -> Option<&'static GoCodeCorrespondence> {
    GO_CODE_CORRESPONDENCES.iter().find(|correspondence| {
        correspondence.go_rule == go_rule && correspondence.go_code == go_code
    })
}

pub(crate) fn declared_checks(
    checks: &[CorrespondingCheck],
    rules: &[RuleDeclaration],
) -> Vec<RuleCheck> {
    checks
        .iter()
        .filter_map(|check| {
            let declaration = rules
                .iter()
                .find(|declaration| declaration.id().as_str() == check.rule())?;
            match check {
                CorrespondingCheck::WholeRule { .. } => Some(RuleCheck::WholeRule {
                    rule: declaration.id().clone(),
                }),
                CorrespondingCheck::OneCode { code, .. } => {
                    declaration
                        .code_declaration(code)
                        .map(|declared| RuleCheck::OneCode {
                            rule: declaration.id().clone(),
                            code: declared.code().clone(),
                        })
                }
            }
        })
        .collect()
}
