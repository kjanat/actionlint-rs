use crate::rule_declarations::RuleDeclaration;
use crate::rule_selectors::RuleCheck;
use crate::rule_selectors::SuppressionSelector;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GoCodeCorrespondence {
    pub go_rule: &'static str,
    pub go_code: &'static str,
    pub checks: &'static [CorrespondingCheck],
}

/// The names that the Go implementation gave to checks of the rules of a caller. A selector may
/// use them in place of the names that the rules declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LegacyRuleNames {
    pub go_rules: &'static [GoRuleCorrespondence],
    pub go_codes: &'static [GoCodeCorrespondence],
}

impl LegacyRuleNames {
    pub fn go_rule_correspondence(self, go_rule: &str) -> Option<&'static GoRuleCorrespondence> {
        self.go_rules
            .iter()
            .find(|correspondence| correspondence.go_rule == go_rule)
    }

    pub fn go_code_correspondence(
        self,
        go_rule: &str,
        go_code: &str,
    ) -> Option<&'static GoCodeCorrespondence> {
        self.go_codes.iter().find(|correspondence| {
            correspondence.go_rule == go_rule && correspondence.go_code == go_code
        })
    }

    pub fn go_rule_ids_selecting(self, rule: &str) -> Vec<&'static str> {
        self.go_rules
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

    pub fn go_rule_selector(
        self,
        go_rule: &str,
        rules: &[RuleDeclaration],
    ) -> Option<SuppressionSelector> {
        let correspondence = self.go_rule_correspondence(go_rule)?;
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
