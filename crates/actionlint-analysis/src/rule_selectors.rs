use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::closest_spelling_counting_every_edit;

use crate::legacy_rule_names::LegacyRuleNames;
use crate::legacy_rule_names::declared_checks;
use crate::rule_declarations::RuleDeclaration;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RuleCheck {
    WholeRule { rule: RuleId },
    OneCode { rule: RuleId, code: DiagnosticCode },
}

impl RuleCheck {
    pub fn rule(&self) -> &RuleId {
        match self {
            Self::WholeRule { rule } | Self::OneCode { rule, .. } => rule,
        }
    }

    pub fn selects(&self, rule: &RuleId, code: &DiagnosticCode) -> bool {
        match self {
            Self::WholeRule { rule: selected } => selected == rule,
            Self::OneCode {
                rule: selected,
                code: selected_code,
            } => selected == rule && selected_code == code,
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::OneCode { rule, code },
                Self::OneCode {
                    rule: other_rule,
                    code: other_code,
                },
            ) => rule == other_rule && code == other_code,
            (Self::WholeRule { .. } | Self::OneCode { .. }, _) => self.rule() == other.rule(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SuppressionSelector {
    WholeRule {
        rule: RuleId,
    },
    OneCode {
        rule: RuleId,
        code: DiagnosticCode,
    },
    GoRule {
        go_rule: String,
        checks: Vec<RuleCheck>,
    },
    GoCode {
        go_rule: String,
        go_code: String,
        checks: Vec<RuleCheck>,
    },
    CodeOfAnyRule {
        code: DiagnosticCode,
        declaring_rules: Vec<RuleId>,
    },
}

impl SuppressionSelector {
    pub fn rules(&self) -> Vec<&RuleId> {
        match self {
            Self::WholeRule { rule } | Self::OneCode { rule, .. } => vec![rule],
            Self::GoRule { checks, .. } | Self::GoCode { checks, .. } => {
                checks.iter().map(RuleCheck::rule).collect()
            }
            Self::CodeOfAnyRule {
                declaring_rules, ..
            } => declaring_rules.iter().collect(),
        }
    }

    pub fn checks(&self) -> Vec<RuleCheck> {
        match self {
            Self::WholeRule { rule } => vec![RuleCheck::WholeRule { rule: rule.clone() }],
            Self::OneCode { rule, code } => vec![RuleCheck::OneCode {
                rule: rule.clone(),
                code: code.clone(),
            }],
            Self::GoRule { checks, .. } | Self::GoCode { checks, .. } => checks.clone(),
            Self::CodeOfAnyRule {
                code,
                declaring_rules,
            } => declaring_rules
                .iter()
                .map(|rule| RuleCheck::OneCode {
                    rule: rule.clone(),
                    code: code.clone(),
                })
                .collect(),
        }
    }

    pub fn selects(&self, rule: &RuleId, code: &DiagnosticCode) -> bool {
        match self {
            Self::WholeRule { rule: selected } => selected == rule,
            Self::OneCode {
                rule: selected,
                code: selected_code,
            } => selected == rule && selected_code == code,
            Self::GoRule { checks, .. } | Self::GoCode { checks, .. } => {
                checks.iter().any(|check| check.selects(rule, code))
            }
            Self::CodeOfAnyRule {
                code: selected_code,
                declaring_rules,
            } => selected_code == code && declaring_rules.contains(rule),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::WholeRule { rule } => rule.to_string(),
            Self::OneCode { rule, code } => format!("{rule}/{code}"),
            Self::GoRule { go_rule, .. } => go_rule.clone(),
            Self::GoCode {
                go_rule, go_code, ..
            } => format!("{go_rule}/{go_code}"),
            Self::CodeOfAnyRule { code, .. } => code.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnresolvedRuleName {
    UnknownRule { rule: String },
    UnknownCode { rule: RuleId, code: String },
}

pub fn selector_naming(
    name: &str,
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
) -> Result<SuppressionSelector, UnresolvedRuleName> {
    let declared = |rule: &str| {
        rules
            .iter()
            .find(|declaration| declaration.id().as_str() == rule)
    };
    let Some((rule_name, code_name)) = name.split_once('/') else {
        if let Some(selector) = legacy_rule_names.go_rule_selector(name, rules) {
            return Ok(selector);
        }
        return declared(name)
            .map(|declaration| SuppressionSelector::WholeRule {
                rule: declaration.id().clone(),
            })
            .ok_or_else(|| UnresolvedRuleName::UnknownRule {
                rule: name.to_owned(),
            });
    };
    let same_named = declared(rule_name).and_then(|declaration| {
        declaration
            .code_declaration(code_name)
            .map(|declared_code| RuleCheck::OneCode {
                rule: declaration.id().clone(),
                code: declared_code.code().clone(),
            })
    });
    let corresponding = legacy_rule_names
        .go_code_correspondence(rule_name, code_name)
        .map(|correspondence| declared_checks(correspondence.checks, rules))
        .unwrap_or_default();
    if corresponding.is_empty() {
        if let Some(RuleCheck::OneCode { rule, code }) = same_named {
            return Ok(SuppressionSelector::OneCode { rule, code });
        }
        let rule = declared(rule_name)
            .map(|declaration| declaration.id().clone())
            .or_else(|| {
                legacy_rule_names
                    .go_rule_correspondence(rule_name)
                    .and_then(|correspondence| RuleId::new(correspondence.go_rule).ok())
            });
        return Err(match rule {
            Some(rule) => UnresolvedRuleName::UnknownCode {
                rule,
                code: code_name.to_owned(),
            },
            None => UnresolvedRuleName::UnknownRule {
                rule: rule_name.to_owned(),
            },
        });
    }
    let mut checks: Vec<RuleCheck> = same_named.into_iter().collect();
    for check in corresponding {
        if !checks.contains(&check) {
            checks.push(check);
        }
    }
    Ok(SuppressionSelector::GoCode {
        go_rule: rule_name.to_owned(),
        go_code: code_name.to_owned(),
        checks,
    })
}

pub fn code_of_any_rule(name: &str, rules: &[RuleDeclaration]) -> Option<SuppressionSelector> {
    if name.contains('/') {
        return None;
    }
    let code = DiagnosticCode::new(name).ok()?;
    let declaring_rules: Vec<RuleId> = rules
        .iter()
        .filter(|declaration| declaration.code_declaration(name).is_some())
        .map(|declaration| declaration.id().clone())
        .collect();
    (!declaring_rules.is_empty()).then_some(SuppressionSelector::CodeOfAnyRule {
        code,
        declaring_rules,
    })
}

/// The declared rule or the legacy rule id that a misspelled rule name most resembles. A legacy
/// rule id counts when it selects a check of the declared rules.
pub fn closest_rule_name(
    name: &str,
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
) -> Option<RuleId> {
    let known: Vec<RuleId> = rules
        .iter()
        .map(|declaration| declaration.id().clone())
        .chain(
            legacy_rule_names
                .go_rules
                .iter()
                .map(|correspondence| correspondence.go_rule)
                .filter(|go_rule| legacy_rule_names.go_rule_selector(go_rule, rules).is_some())
                .filter_map(|go_rule| RuleId::new(go_rule).ok()),
        )
        .collect();
    let closest = closest_spelling_counting_every_edit(name, known.iter().map(RuleId::as_str))?;
    known.iter().find(|rule| rule.as_str() == closest).cloned()
}
