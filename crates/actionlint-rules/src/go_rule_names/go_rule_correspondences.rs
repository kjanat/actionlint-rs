use actionlint_analysis::legacy_rule_names::CorrespondingCheck;
use actionlint_analysis::legacy_rule_names::GoRuleCorrespondence;

const fn whole_rule(rule: &'static str) -> CorrespondingCheck {
    CorrespondingCheck::WholeRule { rule }
}

const fn one_code(rule: &'static str, code: &'static str) -> CorrespondingCheck {
    CorrespondingCheck::OneCode { rule, code }
}

const fn go_rule(
    go_rule: &'static str,
    checks: &'static [CorrespondingCheck],
) -> GoRuleCorrespondence {
    GoRuleCorrespondence { go_rule, checks }
}

/// Each entry lists the checks of this implementation that report what the Go rule reported, from
/// the findings that both implementations report at one position of an input of
/// `crates/actionlint-conformance/go_findings.json` and the `container-runner` entry of
/// the Go rule documentation.
///
/// `scripts/compare.mjs` reads the entries from this file.
///
/// - `container-runner`: [`docs/rules.md`, lines 152 to 159][container-runner]
/// - `glob` checks the pattern of `snapshot.version`: [`glob.go`, lines 82 to 99][glob-snapshot]
///
/// [container-runner]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L152-L159
/// [glob-snapshot]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/glob.go#L82-L99
pub const GO_RULE_CORRESPONDENCES: &[GoRuleCorrespondence] = &[
    go_rule(
        "action-metadata-read",
        &[one_code(
            "missing-local-action",
            "local-actions-mapping-ambiguous-on-windows",
        )],
    ),
    go_rule(
        "action-runtime",
        &[one_code("syntax-check", "disallowed-value")],
    ),
    go_rule("container-runner", &[whole_rule("container-action-runner")]),
    go_rule(
        "context-availability",
        &[
            one_code("expression-reference", "unknown-variable"),
            one_code("syntax-check", "expression-not-allowed"),
        ],
    ),
    go_rule(
        "empty-triggers",
        &[
            one_code("syntax-check", "empty-string"),
            one_code("syntax-check", "unknown-event"),
        ],
    ),
    go_rule(
        "errexit-status",
        &[whole_rule("rshellcheck:errexit-status")],
    ),
    go_rule(
        "event-payload",
        &[
            one_code("expression-reference", "undocumented-event-property"),
            one_code("expression-reference", "unknown-property"),
        ],
    ),
    go_rule(
        "events",
        &[
            whole_rule("cron-schedule"),
            whole_rule("workflow-call-interface"),
            whole_rule("workflow-dispatch-input"),
            one_code("syntax-check", "unknown-event"),
        ],
    ),
    go_rule(
        "expression",
        &[
            one_code("concurrency-group", "missing-concurrency-group"),
            one_code("concurrency-group", "queue-maximum-with-cancel-in-progress"),
            one_code("expression-type", "result-type"),
            one_code("expression-type", "input-default-result-type"),
            one_code("inserted-mapping", "empty-key-in-inserted-mapping"),
            whole_rule("object-rendered-as-text"),
            one_code("runner-label", "empty-runner-label-list"),
            one_code("syntax-check", "disallowed-value"),
            one_code("syntax-check", "expression-not-allowed"),
            one_code("syntax-check", "wrong-value-shape"),
            one_code("workflow-call", "input-value-does-not-match-input-type"),
            one_code(
                "workflow-call",
                "number-input-value-past-the-range-of-a-double",
            ),
        ],
    ),
    go_rule(
        "expression-call",
        &[
            one_code("context-availability", "unavailable-function"),
            one_code("expression-reference", "unknown-function"),
        ],
    ),
    go_rule(
        "expression-reference",
        &[one_code(
            "workflow-call-interface",
            "default-reads-unset-input",
        )],
    ),
    go_rule(
        "expression-syntax",
        &[one_code("syntax-check", "invalid-template")],
    ),
    go_rule(
        "glob",
        &[
            whole_rule("snapshot-version-pattern"),
            one_code("syntax-check", "empty-string"),
        ],
    ),
    go_rule(
        "id",
        &[
            whole_rule("action-input-id"),
            whole_rule("action-output-id"),
            whole_rule("job-id"),
            whole_rule("step-id"),
        ],
    ),
    go_rule(
        "invalid-action-reference",
        &[
            one_code("syntax-check", "invalid-uses-reference"),
            one_code("uses-reference", "character-not-allowed-in-docker-image"),
            one_code("uses-reference", "empty-docker-image-tag"),
        ],
    ),
    go_rule(
        "invalid-dockerfile",
        &[one_code(
            "syntax-check",
            "container-image-without-docker-prefix",
        )],
    ),
    go_rule("job-needs", &[whole_rule("workflow-entry-job")]),
    go_rule(
        "parallel-steps",
        &[one_code("syntax-check", "ambiguous-step-kind")],
    ),
    go_rule(
        "permissions",
        &[one_code("syntax-check", "disallowed-value")],
    ),
    go_rule(
        "shell-name",
        &[one_code("syntax-check", "missing-required-key")],
    ),
    go_rule(
        "syntax-check",
        &[
            one_code(
                "composite-action-output-value",
                "composite-output-without-value",
            ),
            one_code("concurrency-group", "queue-maximum-with-cancel-in-progress"),
            one_code("container-image", "container-without-image"),
            one_code("credentials", "incomplete-registry-credentials"),
            one_code("empty-defaults", "defaults-without-setting"),
            one_code("events", "schedule-without-entries"),
            one_code("expression-type", "result-type"),
            one_code("inserted-mapping", "empty-key-in-inserted-mapping"),
            one_code("matrix", "empty-matrix-exclude-entry"),
            one_code("matrix", "empty-matrix-vector"),
            one_code("numeric-values", "max-parallel-out-of-range"),
            one_code("parallel-steps", "wait-all-set-to-false"),
            one_code("runner-label", "empty-runner-label-list"),
        ],
    ),
    go_rule("unused-suppression", &[whole_rule("inline-suppression")]),
    go_rule(
        "workflow-call",
        &[
            whole_rule("reusable-workflow-path"),
            one_code("syntax-check", "invalid-uses-reference"),
            one_code("uses-reference", "step-uses-names-a-workflow-file"),
        ],
    ),
];
