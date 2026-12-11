use actionlint_rule_api::RuleDeclaration;

use crate::directives::{RuleCheck, SuppressionSelector};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CorrespondingCheck {
    WholeRule {
        rule: &'static str,
    },
    OneCode {
        rule: &'static str,
        code: &'static str,
    },
}

impl CorrespondingCheck {
    pub fn rule(self) -> &'static str {
        match self {
            Self::WholeRule { rule } | Self::OneCode { rule, .. } => rule,
        }
    }

    pub fn text(self) -> String {
        match self {
            Self::WholeRule { rule } => rule.to_owned(),
            Self::OneCode { rule, code } => format!("{rule}/{code}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GoRuleCorrespondence {
    pub go_rule: &'static str,
    pub checks: &'static [CorrespondingCheck],
}

/// Each entry lists the checks of this implementation that report what the Go rule reported, from
/// the paired findings of the same-finding groups in
/// `crates/actionlint-conformance-testing/go_differences.json` and the `container-runner` entry of
/// the Go rule documentation.
///
/// - `container-runner`: [`docs/rules.md`, lines 152 to 159][container-runner]
/// - `glob` checks the pattern of `snapshot.version`: [`glob.go`, lines 82 to 99][glob-snapshot]
///
/// [container-runner]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L152-L159
/// [glob-snapshot]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/glob.go#L82-L99
pub const GO_RULE_CORRESPONDENCES: &[GoRuleCorrespondence] = &[
    GoRuleCorrespondence {
        go_rule: "action-branding",
        checks: &[CorrespondingCheck::OneCode {
            rule: "syntax-check",
            code: "disallowed-value",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "action-runtime",
        checks: &[CorrespondingCheck::OneCode {
            rule: "syntax-check",
            code: "disallowed-value",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "container-runner",
        checks: &[CorrespondingCheck::WholeRule {
            rule: "container-action-runner",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "context-availability",
        checks: &[
            CorrespondingCheck::OneCode {
                rule: "expression-reference",
                code: "unknown-variable",
            },
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "expression-not-allowed",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "empty-triggers",
        checks: &[
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "empty-string",
            },
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "unknown-event",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "event-payload",
        checks: &[
            CorrespondingCheck::OneCode {
                rule: "expression-reference",
                code: "undocumented-event-property",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-reference",
                code: "unknown-property",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "events",
        checks: &[
            CorrespondingCheck::WholeRule {
                rule: "cron-schedule",
            },
            CorrespondingCheck::WholeRule {
                rule: "workflow-call-interface",
            },
            CorrespondingCheck::WholeRule {
                rule: "workflow-dispatch-input",
            },
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "unknown-event",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "expression",
        checks: &[
            CorrespondingCheck::OneCode {
                rule: "concurrency-group",
                code: "missing-concurrency-group",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "result-type-in-run-startup-field",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "result-type-in-job-field",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "result-type-in-step-field",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "result-type-in-step-setting-the-runner-ignores",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "input-default-result-type",
            },
            CorrespondingCheck::OneCode {
                rule: "inserted-mapping",
                code: "empty-key-in-inserted-mapping",
            },
            CorrespondingCheck::WholeRule {
                rule: "object-rendered-as-text",
            },
            CorrespondingCheck::OneCode {
                rule: "runner-label",
                code: "empty-runner-label-list",
            },
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "disallowed-value",
            },
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "expression-not-allowed",
            },
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "wrong-value-shape",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "expression-call",
        checks: &[
            CorrespondingCheck::OneCode {
                rule: "context-availability",
                code: "unavailable-function",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-reference",
                code: "unknown-function",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "expression-reference",
        checks: &[CorrespondingCheck::OneCode {
            rule: "workflow-call-interface",
            code: "default-reads-unset-input",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "expression-syntax",
        checks: &[CorrespondingCheck::OneCode {
            rule: "syntax-check",
            code: "invalid-template",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "glob",
        checks: &[CorrespondingCheck::WholeRule {
            rule: "snapshot-version-pattern",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "id",
        checks: &[
            CorrespondingCheck::WholeRule {
                rule: "action-input-id",
            },
            CorrespondingCheck::WholeRule {
                rule: "action-output-id",
            },
            CorrespondingCheck::WholeRule { rule: "job-id" },
            CorrespondingCheck::WholeRule { rule: "step-id" },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "invalid-action-reference",
        checks: &[
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "invalid-uses-reference",
            },
            CorrespondingCheck::OneCode {
                rule: "uses-reference",
                code: "character-not-allowed-in-docker-image",
            },
            CorrespondingCheck::OneCode {
                rule: "uses-reference",
                code: "empty-docker-image-tag",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "job-needs",
        checks: &[CorrespondingCheck::WholeRule {
            rule: "workflow-entry-job",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "misspelled-action-metadata-key",
        checks: &[CorrespondingCheck::OneCode {
            rule: "syntax-check",
            code: "ignored-unknown-key",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "parallel-steps",
        checks: &[CorrespondingCheck::OneCode {
            rule: "syntax-check",
            code: "ambiguous-step-kind",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "permissions",
        checks: &[CorrespondingCheck::OneCode {
            rule: "syntax-check",
            code: "disallowed-value",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "shell-name",
        checks: &[CorrespondingCheck::OneCode {
            rule: "syntax-check",
            code: "missing-required-key",
        }],
    },
    GoRuleCorrespondence {
        go_rule: "syntax-check",
        checks: &[
            CorrespondingCheck::OneCode {
                rule: "composite-action-output-value",
                code: "composite-output-without-value",
            },
            CorrespondingCheck::OneCode {
                rule: "container-image",
                code: "job-container-mapping-without-image-key",
            },
            CorrespondingCheck::OneCode {
                rule: "credentials",
                code: "incomplete-registry-credentials",
            },
            CorrespondingCheck::OneCode {
                rule: "empty-defaults",
                code: "defaults-without-setting",
            },
            CorrespondingCheck::OneCode {
                rule: "events",
                code: "schedule-without-entries",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "result-type-in-run-startup-field",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "result-type-in-job-field",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "result-type-in-step-field",
            },
            CorrespondingCheck::OneCode {
                rule: "expression-type",
                code: "result-type-in-step-setting-the-runner-ignores",
            },
            CorrespondingCheck::OneCode {
                rule: "inserted-mapping",
                code: "empty-key-in-inserted-mapping",
            },
            CorrespondingCheck::OneCode {
                rule: "matrix",
                code: "empty-matrix-vector",
            },
            CorrespondingCheck::OneCode {
                rule: "numeric-values",
                code: "max-parallel-out-of-range",
            },
            CorrespondingCheck::OneCode {
                rule: "parallel-steps",
                code: "wait-all-set-to-false",
            },
            CorrespondingCheck::OneCode {
                rule: "runner-label",
                code: "empty-runner-label-list",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "workflow-call",
        checks: &[
            CorrespondingCheck::WholeRule {
                rule: "reusable-workflow-path",
            },
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "invalid-uses-reference",
            },
            CorrespondingCheck::OneCode {
                rule: "uses-reference",
                code: "step-uses-names-a-workflow-file",
            },
            CorrespondingCheck::OneCode {
                rule: "uses-reference",
                code: "composite-step-uses-names-a-workflow-file",
            },
        ],
    },
];

pub fn go_rule_correspondence(go_rule: &str) -> Option<&'static GoRuleCorrespondence> {
    GO_RULE_CORRESPONDENCES
        .iter()
        .find(|correspondence| correspondence.go_rule == go_rule)
}

pub fn go_rule_ids_selecting(rule: &str) -> Vec<&'static str> {
    GO_RULE_CORRESPONDENCES
        .iter()
        .filter(|correspondence| {
            correspondence
                .checks
                .iter()
                .any(|check| check.rule() == rule)
        })
        .map(|correspondence| correspondence.go_rule)
        .collect()
}

pub fn go_rule_selector(go_rule: &str, rules: &[RuleDeclaration]) -> Option<SuppressionSelector> {
    let correspondence = go_rule_correspondence(go_rule)?;
    let same_named_rule = rules
        .iter()
        .find(|declaration| declaration.id().as_str() == go_rule)
        .map(|declaration| RuleCheck::WholeRule {
            rule: declaration.id().clone(),
        });
    let mapped: Vec<RuleCheck> =
        correspondence
            .checks
            .iter()
            .filter_map(|check| {
                let declaration = rules
                    .iter()
                    .find(|declaration| declaration.id().as_str() == check.rule())?;
                match check {
                    CorrespondingCheck::WholeRule { .. } => Some(RuleCheck::WholeRule {
                        rule: declaration.id().clone(),
                    }),
                    CorrespondingCheck::OneCode { code, .. } => declaration
                        .code_declaration(code)
                        .map(|declared| RuleCheck::OneCode {
                            rule: declaration.id().clone(),
                            code: declared.code().clone(),
                        }),
                }
            })
            .collect();
    let checks: Vec<RuleCheck> = same_named_rule.into_iter().chain(mapped).collect();
    (!checks.is_empty()).then(|| SuppressionSelector::GoRule {
        go_rule: correspondence.go_rule.to_owned(),
        checks,
    })
}
