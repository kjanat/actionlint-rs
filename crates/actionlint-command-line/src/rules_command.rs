use std::fmt::Write;

use actionlint::diagnostic::Severity;
use actionlint::rule_api::{RuleDeclaration, subject_description};
use actionlint::{RuleEnablement, builtin_rule_enablement, builtin_rule_set};
use fujo::{CliError, Command, arg, group};
use serde::Serialize;

use crate::operational_failure::operational_failure;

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

pub fn builtin_rule_listings() -> Result<RulesListing, CliError> {
    let rules = builtin_rule_set().map_err(|error| operational_failure("INVALID_RULES", error))?;
    let enablement =
        builtin_rule_enablement().map_err(|error| operational_failure("INVALID_RULES", error))?;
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

fn list_command() -> Command {
    Command::new("list")
        .describe("List every rule with its subject, where the subject occurs, its codes, their default severities and whether it is enabled by default")
        .inputs(())
        .action(|context, (), ()| {
            let listing = builtin_rule_listings()?;
            if context.out.options().json {
                context.out.json(&listing)?;
            } else {
                context.out.raw_stdout(&render_rules_listing(&listing));
            }
            Ok(())
        })
}

fn explain_command() -> Command {
    let rule = arg::string("rule").describe("Rule id, such as deprecated-commands");
    Command::new("explain")
        .describe("Describe one rule")
        .inputs(rule)
        .action(|context, rule: &String, ()| {
            let listing = builtin_rule_listings()?;
            let Some(found) = listing.rules.iter().find(|listed| &listed.rule == rule) else {
                return Err(CliError::new(
                    "UNKNOWN_RULE",
                    format!("there is no rule \"{rule}\"; actionlint rules list prints every rule"),
                )
                .exit_code(2));
            };
            if context.out.options().json {
                context.out.json(found)?;
            } else {
                let mut text = String::new();
                render_rule_listing(found, &mut text);
                context.out.raw_stdout(&text);
            }
            Ok(())
        })
}

pub fn rules_command() -> Command {
    group("rules")
        .describe("List and explain the lint rules")
        .command(list_command())
        .command(explain_command())
}
