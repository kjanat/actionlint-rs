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

// Each Go rule id below names no rule of this implementation, and the listed checks report what the Go rule reported, as the paired findings in crates/actionlint-conformance-testing/go_differences.json show.
pub const GO_RULE_CORRESPONDENCES: &[GoRuleCorrespondence] = &[
    GoRuleCorrespondence {
        go_rule: "expression",
        checks: &[
            CorrespondingCheck::WholeRule {
                rule: "object-rendered-as-text",
            },
            CorrespondingCheck::OneCode {
                rule: "syntax-check",
                code: "wrong-value-shape",
            },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "id",
        checks: &[
            CorrespondingCheck::WholeRule { rule: "job-id" },
            CorrespondingCheck::WholeRule { rule: "step-id" },
        ],
    },
    GoRuleCorrespondence {
        go_rule: "invalid-action-reference",
        checks: &[CorrespondingCheck::OneCode {
            rule: "syntax-check",
            code: "invalid-uses-reference",
        }],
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
    let checks: Vec<RuleCheck> =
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
                        .declared_code(code)
                        .map(|declared| RuleCheck::OneCode {
                            rule: declaration.id().clone(),
                            code: declared.code.clone(),
                        }),
                }
            })
            .collect();
    (!checks.is_empty()).then(|| SuppressionSelector::GoRule {
        go_rule: correspondence.go_rule.to_owned(),
        checks,
    })
}
