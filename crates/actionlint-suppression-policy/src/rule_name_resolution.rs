use actionlint_diagnostic::{DiagnosticCode, RuleId};
use actionlint_rule_api::RuleDeclaration;

use crate::directives::{RuleCheck, SuppressionSelector};
use crate::go_code_correspondence::{declared_checks, go_code_correspondence};
use crate::go_rule_correspondence::{go_rule_correspondence, go_rule_selector};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnresolvedRuleName {
    UnknownRule { rule: String },
    UnknownCode { rule: RuleId, code: String },
}

pub fn selector_naming(
    name: &str,
    rules: &[RuleDeclaration],
) -> Result<SuppressionSelector, UnresolvedRuleName> {
    let declared = |rule: &str| {
        rules
            .iter()
            .find(|declaration| declaration.id().as_str() == rule)
    };
    let Some((rule_name, code_name)) = name.split_once('/') else {
        if let Some(selector) = go_rule_selector(name, rules) {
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
    let corresponding = go_code_correspondence(rule_name, code_name)
        .map(|correspondence| declared_checks(correspondence.checks, rules))
        .unwrap_or_default();
    if corresponding.is_empty() {
        if let Some(RuleCheck::OneCode { rule, code }) = same_named {
            return Ok(SuppressionSelector::OneCode { rule, code });
        }
        let rule = declared(rule_name)
            .map(|declaration| declaration.id().clone())
            .or_else(|| {
                go_rule_correspondence(rule_name)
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
