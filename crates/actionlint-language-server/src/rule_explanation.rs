use std::error::Error;
use std::fmt::{self, Write};

use actionlint::diagnostic::{InvalidIdentifier, Severity};
use actionlint::rule_api::{
    GithubRunEffect, InvalidRuleDeclaration, RuleDeclaration, subject_description,
};
use actionlint::{
    RuleEnablement, builtin_rule_enablement, builtin_rule_set, go_rule_correspondence,
    go_rule_ids_selecting,
};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleCodeListing {
    pub code: String,
    pub default_severity: &'static str,
    pub effect_on_github_run: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleCodeFamilyListing {
    pub prefix: String,
    pub pattern: String,
    pub effect_on_github_run: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleListing {
    pub rule: String,
    pub description: String,
    pub subject: &'static str,
    pub subject_occurs_in: &'static str,
    pub enabled_by_default: bool,
    pub codes: Vec<RuleCodeListing>,
    pub code_families: Vec<RuleCodeFamilyListing>,
    pub script_languages: Vec<String>,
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

pub(crate) fn effect_on_github_run_name(effect: GithubRunEffect) -> &'static str {
    match effect {
        GithubRunEffect::RunFailsAtLoadOrStartup => "the run fails at load or startup",
        GithubRunEffect::StepOrJobFailsWhenReached => "the step or job fails when reached",
        GithubRunEffect::StepFailsWhenTheRunnerLoadsTheAction => {
            "the step that uses the action fails when the runner loads it"
        }
        GithubRunEffect::JobFailsWhileTheRunnerSetsItUp => {
            "the job fails while the runner sets it up"
        }
        GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing => {
            "the run succeeds while the step or job does nothing"
        }
        GithubRunEffect::NoEffectOnTheRun => "the run is unaffected",
    }
}

const UNDESCRIBED_SUBJECT: &str = "the places its plugin selects";

pub(crate) fn listing(declaration: &RuleDeclaration, enablement: &RuleEnablement) -> RuleListing {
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
                effect_on_github_run: effect_on_github_run_name(declared.effect_on_github_run),
            })
            .collect(),
        code_families: declaration
            .code_families()
            .iter()
            .map(|family| RuleCodeFamilyListing {
                prefix: family.prefix.clone(),
                pattern: family.pattern(),
                effect_on_github_run: effect_on_github_run_name(family.effect_on_github_run),
            })
            .collect(),
        script_languages: declaration.script_languages().to_vec(),
    }
}

pub fn builtin_rule_listings() -> Result<RulesListing, RuleListingError> {
    rule_listings_with_plugin_rules(&[])
}

pub fn rule_listings_with_plugin_rules(
    plugin_rules: &[RuleDeclaration],
) -> Result<RulesListing, RuleListingError> {
    let mut declarations = builtin_rule_set()
        .map_err(RuleListingError::InvalidRuleDeclaration)?
        .declarations();
    declarations.extend_from_slice(plugin_rules);
    rule_listings_of(&declarations)
}

pub fn rule_listings_of(
    declarations: &[RuleDeclaration],
) -> Result<RulesListing, RuleListingError> {
    let enablement = builtin_rule_enablement().map_err(RuleListingError::InvalidRuleIdentifier)?;
    let mut rules: Vec<RuleListing> = declarations
        .iter()
        .map(|declaration| listing(declaration, &enablement))
        .collect();
    rules.sort_by(|left, right| left.rule.cmp(&right.rule));
    Ok(RulesListing { rules })
}

fn enablement_word(enabled: bool) -> &'static str {
    if enabled { "enabled" } else { "disabled" }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleCodeDetail {
    Severity,
    SeverityAndEffect,
}

pub fn render_rule_listing(rule: &RuleListing, detail: RuleCodeDetail, text: &mut String) {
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
    if !rule.script_languages.is_empty() {
        let _ = writeln!(
            text,
            "  script languages: {}",
            rule.script_languages.join(", ")
        );
    }
    for code in &rule.codes {
        let _ = write!(text, "  code: {} ({})", code.code, code.default_severity);
        if detail == RuleCodeDetail::SeverityAndEffect {
            let _ = write!(
                text,
                "\n    effect on the run: {}",
                code.effect_on_github_run
            );
        }
        text.push('\n');
    }
    for family in &rule.code_families {
        let _ = write!(
            text,
            "  codes: {} (the severity of each finding)",
            family.pattern
        );
        if detail == RuleCodeDetail::SeverityAndEffect {
            let _ = write!(
                text,
                "\n    effect on the run: {}",
                family.effect_on_github_run
            );
        }
        text.push('\n');
    }
}

pub fn render_rules_listing(listing: &RulesListing) -> String {
    let mut text = String::new();
    for (index, rule) in listing.rules.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        render_rule_listing(rule, RuleCodeDetail::Severity, &mut text);
    }
    text
}

pub fn rule_explanation(listing: &RulesListing, rule: &str) -> Option<String> {
    let found = listing.rules.iter().find(|listed| listed.rule == rule);
    let correspondence = go_rule_correspondence(rule);
    let mut text = String::new();
    match found {
        Some(found) => {
            render_rule_listing(found, RuleCodeDetail::SeverityAndEffect, &mut text);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_on_the_run_has_a_description() {
        similar_asserts::assert_eq!(
            actual: [
                GithubRunEffect::RunFailsAtLoadOrStartup,
                GithubRunEffect::StepOrJobFailsWhenReached,
                GithubRunEffect::StepFailsWhenTheRunnerLoadsTheAction,
                GithubRunEffect::JobFailsWhileTheRunnerSetsItUp,
                GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing,
                GithubRunEffect::NoEffectOnTheRun,
            ]
            .map(effect_on_github_run_name),
            expected: [
                "the run fails at load or startup",
                "the step or job fails when reached",
                "the step that uses the action fails when the runner loads it",
                "the job fails while the runner sets it up",
                "the run succeeds while the step or job does nothing",
                "the run is unaffected",
            ]
        );
    }
}
