use actionlint_language_server::{
    RulesListing, builtin_rule_listings, render_rules_listing, rule_explanation,
};
use fujo::{CliError, Command, arg, group};

use crate::operational_failure::operational_failure;

fn listings() -> Result<RulesListing, CliError> {
    builtin_rule_listings().map_err(|error| operational_failure("INVALID_RULES", error))
}

fn list_command() -> Command {
    Command::new("list")
        .describe("List every rule with its subject, where the subject occurs, its codes, their default severities and whether it is enabled by default")
        .inputs(())
        .action(|context, (), ()| {
            let listing = listings()?;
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
            let listing = listings()?;
            let unknown_rule = || {
                CliError::new(
                    "UNKNOWN_RULE",
                    format!("there is no rule \"{rule}\"; actionlint rules list prints every rule"),
                )
                .exit_code(2)
            };
            if context.out.options().json {
                let found = listing
                    .rules
                    .iter()
                    .find(|listed| &listed.rule == rule)
                    .ok_or_else(unknown_rule)?;
                context.out.json(found)?;
            } else {
                let text = rule_explanation(&listing, rule).ok_or_else(unknown_rule)?;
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
