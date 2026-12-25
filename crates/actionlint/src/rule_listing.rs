use std::error::Error;
use std::fmt::{self, Write};

use actionlint_builtin_rules::builtin_rule_set;
use actionlint_builtin_rules::go_rule_names::GO_RULE_NAMES;
use actionlint_diagnostic::{GithubRejection, Severity};
use actionlint_rule_analysis::rule_declarations::{InvalidRuleDeclaration, RuleDeclaration};
use actionlint_rule_analysis::rule_interface::RuleDefaultState;
use actionlint_rule_analysis::subject_descriptions::subject_description;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleCodeListing {
    pub code: String,
    pub default_severity: &'static str,
    pub enabled_by_default: bool,
    pub github_rejection: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleCodeFamilyListing {
    pub prefix: String,
    pub pattern: String,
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
}

impl fmt::Display for RuleListingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRuleDeclaration(error) => error.fmt(formatter),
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

pub(crate) fn github_rejection_name(rejection: Option<GithubRejection>) -> &'static str {
    match rejection {
        None => "GitHub accepts the text",
        Some(GithubRejection::WhenGithubLoadsTheFile) => {
            "GitHub rejects the text when it loads the file"
        }
        Some(GithubRejection::WhereGithubEvaluatesThePlace) => {
            "GitHub rejects the value where it evaluates the place"
        }
    }
}

const UNDESCRIBED_SUBJECT: &str = "the places its plugin selects";

fn is_enabled_by_default(state: RuleDefaultState) -> bool {
    match state {
        RuleDefaultState::EnabledByDefault => true,
        RuleDefaultState::DisabledUntilTheConfigurationEnablesIt => false,
    }
}

pub(crate) fn listing(declaration: &RuleDeclaration) -> RuleListing {
    RuleListing {
        rule: declaration.id().to_string(),
        description: declaration.description().to_owned(),
        subject: declaration.subject(),
        subject_occurs_in: subject_description(declaration.subject())
            .map_or(UNDESCRIBED_SUBJECT, |subject| subject.occurs_in),
        enabled_by_default: is_enabled_by_default(declaration.default_state()),
        codes: declaration
            .codes()
            .iter()
            .map(|declared| RuleCodeListing {
                code: declared.code.to_string(),
                default_severity: severity_name(declared.default_severity),
                enabled_by_default: is_enabled_by_default(declared.default_state),
                github_rejection: github_rejection_name(declared.github_rejection),
            })
            .collect(),
        code_families: declaration
            .code_families()
            .iter()
            .map(|family| RuleCodeFamilyListing {
                prefix: family.prefix.clone(),
                pattern: family.pattern(),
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
    Ok(rule_listings_of(&declarations))
}

pub fn rule_listings_of(declarations: &[RuleDeclaration]) -> RulesListing {
    let mut rules: Vec<RuleListing> = declarations.iter().map(listing).collect();
    rules.sort_by(|left, right| left.rule.cmp(&right.rule));
    RulesListing { rules }
}

fn enablement_word(enabled: bool) -> &'static str {
    if enabled { "enabled" } else { "disabled" }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleCodeDetail {
    Severity,
    SeverityAndGithubRejection,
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
        let state = if code.enabled_by_default {
            ""
        } else {
            ", disabled by default"
        };
        let _ = write!(
            text,
            "  code: {} ({}{state})",
            code.code, code.default_severity
        );
        if detail == RuleCodeDetail::SeverityAndGithubRejection {
            let _ = write!(text, "\n    GitHub rejection: {}", code.github_rejection);
        }
        text.push('\n');
    }
    for family in &rule.code_families {
        let _ = writeln!(
            text,
            "  codes: {} (the severity of each finding)",
            family.pattern
        );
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
    let correspondence = GO_RULE_NAMES.go_rule_correspondence(rule);
    let mut text = String::new();
    match found {
        Some(found) => {
            render_rule_listing(found, RuleCodeDetail::SeverityAndGithubRejection, &mut text);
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
    for go_rule in GO_RULE_NAMES.go_rule_ids_selecting(rule) {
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
    fn every_github_rejection_has_a_description() {
        similar_asserts::assert_eq!(
            actual: [
                None,
                Some(GithubRejection::WhenGithubLoadsTheFile),
                Some(GithubRejection::WhereGithubEvaluatesThePlace),
            ]
            .map(github_rejection_name),
            expected: [
                "GitHub accepts the text",
                "GitHub rejects the text when it loads the file",
                "GitHub rejects the value where it evaluates the place",
            ]
        );
    }
}
