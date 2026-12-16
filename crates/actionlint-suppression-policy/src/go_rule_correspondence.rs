use actionlint_rule_api::RuleDeclaration;

use crate::directives::{RuleCheck, SuppressionSelector};
use crate::go_code_correspondence::declared_checks;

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
/// the findings that both implementations report at one position of an input of
/// `crates/actionlint-conformance-testing/go_findings.json` and the `container-runner` entry of
/// the Go rule documentation.
///
/// The build script reads the entries from `go_rule_correspondences.json`, and
/// `scripts/compare.mjs` pairs Go and Rust findings with the same file.
///
/// - `container-runner`: [`docs/rules.md`, lines 152 to 159][container-runner]
/// - `glob` checks the pattern of `snapshot.version`: [`glob.go`, lines 82 to 99][glob-snapshot]
///
/// [container-runner]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L152-L159
/// [glob-snapshot]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/glob.go#L82-L99
pub const GO_RULE_CORRESPONDENCES: &[GoRuleCorrespondence] =
    include!(concat!(env!("OUT_DIR"), "/go_rule_correspondences.rs"));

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
    let mapped = declared_checks(correspondence.checks, rules);
    let checks: Vec<RuleCheck> = same_named_rule.into_iter().chain(mapped).collect();
    (!checks.is_empty()).then(|| SuppressionSelector::GoRule {
        go_rule: correspondence.go_rule.to_owned(),
        checks,
    })
}
