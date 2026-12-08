use std::error::Error;
use std::fmt::{self, Write};

use actionlint::diagnostic::{InvalidIdentifier, Severity};
use actionlint::rule_api::{InvalidRuleDeclaration, RuleDeclaration, subject_description};
use actionlint::{
    RuleEnablement, builtin_rule_enablement, builtin_rule_set, go_rule_correspondence,
    go_rule_ids_selecting,
};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleCodeListing {
    pub code: String,
    pub default_severity: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleListing {
    pub rule: String,
    pub description: String,
    pub subject: &'static str,
    pub subject_occurs_in: &'static str,
    pub enabled_by_default: bool,
    pub codes: Vec<RuleCodeListing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RulesListing {
    pub rules: Vec<RuleListing>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleListingError {
    InvalidRuleDeclaration(InvalidRuleDeclaration),
    InvalidRuleIdentifier(InvalidIdentifier),
}

impl fmt::Display for RuleListingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRuleDeclaration(error) => error.fmt(formatter),
            Self::InvalidRuleIdentifier(error) => error.fmt(formatter),
        }
    }
}

impl Error for RuleListingError {}

pub fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "information",
    }
}

const UNDESCRIBED_SUBJECT: &str = "the places its plugin selects";

fn listing(declaration: &RuleDeclaration, enablement: &RuleEnablement) -> RuleListing {
    RuleListing {
        rule: declaration.id().to_string(),
        description: declaration.description().to_owned(),
        subject: declaration.subject(),
        subject_occurs_in: subject_description(declaration.subject())
            .map_or(UNDESCRIBED_SUBJECT, |subject| subject.occurs_in),
        enabled_by_default: enablement.state_of(declaration.id()).is_enabled(),
        codes: declaration
            .codes()
            .iter()
            .map(|declared| RuleCodeListing {
                code: declared.code.to_string(),
                default_severity: severity_name(declared.default_severity),
            })
            .collect(),
    }
}

pub fn builtin_rule_listings() -> Result<RulesListing, RuleListingError> {
    let rules = builtin_rule_set().map_err(RuleListingError::InvalidRuleDeclaration)?;
    let enablement = builtin_rule_enablement().map_err(RuleListingError::InvalidRuleIdentifier)?;
    let mut rules: Vec<RuleListing> = rules
        .declarations()
        .iter()
        .map(|declaration| listing(declaration, &enablement))
        .collect();
    rules.sort_by(|left, right| left.rule.cmp(&right.rule));
    Ok(RulesListing { rules })
}

fn enablement_word(enabled: bool) -> &'static str {
    if enabled { "enabled" } else { "disabled" }
}

pub fn render_rule_listing(rule: &RuleListing, text: &mut String) {
    let _ = writeln!(
        text,
        "{} ({} by default)",
        rule.rule,
        enablement_word(rule.enabled_by_default)
    );
    let _ = writeln!(text, "  {}", rule.description);
    let _ = writeln!(
        text,
        "  subject: {}, which occurs in {}",
        rule.subject, rule.subject_occurs_in
    );
    for code in &rule.codes {
        let _ = writeln!(text, "  code: {} ({})", code.code, code.default_severity);
    }
}

pub fn render_rules_listing(listing: &RulesListing) -> String {
    let mut text = String::new();
    for (index, rule) in listing.rules.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        render_rule_listing(rule, &mut text);
    }
    text
}

pub fn rule_explanation(listing: &RulesListing, rule: &str) -> Option<String> {
    let found = listing.rules.iter().find(|listed| listed.rule == rule);
    let correspondence = go_rule_correspondence(rule);
    let mut text = String::new();
    match found {
        Some(found) => render_rule_listing(found, &mut text),
        None => {
            let _ = writeln!(text, "{rule} (a rule id of the Go implementation)");
        }
    }
    if let Some(correspondence) = correspondence {
        let checks: Vec<String> = correspondence
            .checks
            .iter()
            .map(|check| check.text())
            .collect();
        let _ = writeln!(
            text,
            "  a suppression or ignore that names \"{rule}\" also selects what the Go rule reported there: {}",
            checks.join(", ")
        );
    } else if found.is_none() {
        return None;
    }
    for go_rule in go_rule_ids_selecting(rule) {
        let _ = writeln!(
            text,
            "  a suppression or ignore that names the Go rule id \"{go_rule}\" also selects this rule"
        );
    }
    Some(text)
}
