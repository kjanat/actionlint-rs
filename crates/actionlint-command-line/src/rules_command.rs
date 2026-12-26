use actionlint::CheckSettings;
use actionlint::ConfigurationChoice;
use actionlint::ConfiguredPlugin;
use actionlint::RulesListing;
use actionlint::effective_settings;
use actionlint::load_plugins;
use actionlint::project_root_of_the_working_directory;
use actionlint::render_rules_listing;
use actionlint::rule_explanation;
use actionlint::rule_listings_with_plugin_rules;
use actionlint_native_host_implementations::native_file_system::NativeFileSystem;
use actionlint_native_host_implementations::user_cache_directory::user_cache_directory_of;
use actionlint_plugin_host::PluginLimits;
use actionlint_plugin_host::WasmtimeRuleProviderLoader;
use fujo::CliError;
use fujo::Command;
use fujo::arg;
use fujo::group;

use crate::native_check_host::CACHE_APPLICATION_DIRECTORY;
use crate::operational_failure::operational_failure;
use crate::project_input_flags::configuration_choice_from_environment;

fn listings() -> Result<RulesListing, CliError> {
    let project_root = project_root_of_the_working_directory(&NativeFileSystem)
        .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))?;
    let settings = effective_settings(
        &NativeFileSystem,
        &project_root,
        &CheckSettings {
            configuration: configuration_choice_from_environment(
                ConfigurationChoice::DiscoverInProjectRoot,
            ),
            ..CheckSettings::default()
        },
        None,
    )
    .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))?;
    let configured: Vec<ConfiguredPlugin> = settings
        .plugin_components
        .into_iter()
        .map(|plugin| plugin.value)
        .collect();
    let plugins = load_plugins(
        &configured,
        &NativeFileSystem,
        &WasmtimeRuleProviderLoader::in_user_cache_directory(
            PluginLimits::default(),
            user_cache_directory_of(CACHE_APPLICATION_DIRECTORY),
        ),
    )
    .map_err(|error| operational_failure("PLUGIN_FAILED", error))?;
    rule_listings_with_plugin_rules(&plugins.declarations())
        .map_err(|error| operational_failure("INVALID_RULES", error))
}

fn list_command() -> Command {
    Command::new("list")
        .describe("List every built-in rule and every rule of the configured plugins with its subject, where the subject occurs, the script languages it reads, its codes, their default severities and whether it is enabled by default")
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
                CliError::new("UNKNOWN_RULE", format!("there is no rule \"{rule}\""))
                    .exit_code(2)
                    .suggest("run actionlint rules list to see every rule")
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
