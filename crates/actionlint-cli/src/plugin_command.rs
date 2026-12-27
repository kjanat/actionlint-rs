use std::fs;
use std::path::Path;
use std::path::PathBuf;

use actionlint::ConfigurationChoice;
use actionlint::ConfiguredPlugin;
use actionlint::RuleCodeDetail;
use actionlint::RuleListing;
use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::NO_PLUGIN_OPTIONS;
use actionlint::configuration::default_configuration_file_path;
use actionlint::configuration::editing::ConfigurationEditError;
use actionlint::configuration::editing::PluginEntry;
use actionlint::configuration::editing::add_plugin;
use actionlint::configuration::editing::remove_plugin;
use actionlint::load_configuration;
use actionlint::load_plugins;
use actionlint::project_root_of_the_working_directory;
use actionlint::render_rule_listing;
use actionlint::rule_listings_of;
use actionlint_native_host_implementations::native_file_system::NativeFileSystem;
use actionlint_native_host_implementations::user_cache_directory::user_cache_directory_of;
use actionlint_plugin_host::PluginLimits;
use actionlint_plugin_host::WasmtimeRuleProviderLoader;
use actionlint_project_loading::host_ports::display_path_from_working_directory;
use fujo::CliError;
use fujo::Command;
use fujo::arg;
use fujo::flag;
use fujo::group;
use serde::Serialize;

use crate::native_check_host::CACHE_APPLICATION_DIRECTORY;
use crate::operational_failure::operational_failure;
use crate::operational_failure::with_help;

struct EditedConfiguration {
    path: PathBuf,
    name: String,
    format: ConfigurationFormat,
    text: String,
}

fn project_root() -> Result<PathBuf, CliError> {
    project_root_of_the_working_directory(&NativeFileSystem)
        .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))
}

fn component_path_from_the_project_root(
    project_root: &Path,
    component: &Path,
) -> Result<String, CliError> {
    let absolute = |path: &Path| {
        std::path::absolute(path).map_err(|error| {
            operational_failure("PLUGIN_FAILED", format!("{}: {error}", path.display()))
        })
    };
    Ok(
        display_path_from_working_directory(&absolute(project_root)?, &absolute(component)?)
            .to_string_lossy()
            .into_owned(),
    )
}

fn configuration_to_edit(
    project_root: &Path,
    explicit: Option<&PathBuf>,
) -> Result<Option<EditedConfiguration>, CliError> {
    let choice = explicit.map_or(ConfigurationChoice::DiscoverInProjectRoot, |path| {
        ConfigurationChoice::UseFile(path.clone())
    });
    let loaded = load_configuration(&NativeFileSystem, project_root, &choice)
        .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))?;
    Ok(loaded.map(|loaded| EditedConfiguration {
        format: loaded.parsed.configuration.format,
        name: loaded.source.name().to_owned(),
        path: loaded.path,
        text: loaded.source.text().to_owned(),
    }))
}

fn write_configuration(path: &Path, text: &str) -> Result<(), CliError> {
    if let Some(directory) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(directory).map_err(|error| {
            operational_failure(
                "CONFIGURATION_WRITE_FAILED",
                format!("{}: {error}", directory.display()),
            )
        })?;
    }
    fs::write(path, text).map_err(|error| {
        operational_failure(
            "CONFIGURATION_WRITE_FAILED",
            format!("{}: {error}", path.display()),
        )
    })
}

fn edit_failure(error: ConfigurationEditError) -> CliError {
    with_help(
        CliError::new("CONFIGURATION_EDIT_FAILED", error.to_string()).exit_code(2),
        error.help(),
    )
}

fn configuration_flag() -> fujo::Input<PathBuf> {
    flag::path("config").value_hint("path").describe(
        "Configuration file to edit instead of .github/actionlint.{yaml,yml,json,jsonc,toml}",
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct PluginInConfigurationFile {
    plugin: String,
    configuration_file: String,
}

fn install_command() -> Command {
    let component = arg::path("component").describe("WebAssembly component file of the plugin");
    Command::new("install")
        .describe("Load a plugin component and declare it under plugins in the configuration file")
        .inputs((component, configuration_flag()))
        .action(|context, (component, configuration), ()| {
            let plugins = load_plugins(
                &[ConfiguredPlugin::component(
                    component.clone(),
                    NO_PLUGIN_OPTIONS.to_owned(),
                )],
                &NativeFileSystem,
                &WasmtimeRuleProviderLoader::in_user_cache_directory(
                    PluginLimits::default(),
                    user_cache_directory_of(CACHE_APPLICATION_DIRECTORY),
                ),
            )
            .map_err(|error| operational_failure("PLUGIN_FAILED", error))?;
            let Some(name) = plugins.names().into_iter().next() else {
                return Err(operational_failure(
                    "PLUGIN_FAILED",
                    "the component declares no plugin",
                ));
            };
            let project_root = project_root()?;
            let entry = PluginEntry {
                name: name.clone(),
                component: component_path_from_the_project_root(&project_root, component)?,
            };
            let existing = configuration_to_edit(&project_root, configuration)?;
            let (path, display_name, edited) = match existing {
                Some(existing) => (
                    existing.path,
                    existing.name,
                    add_plugin(&existing.text, existing.format, &entry).map_err(edit_failure)?,
                ),
                None => {
                    let path = default_configuration_file_path(ConfigurationFormat::Toml);
                    (
                        project_root.join(path),
                        path.to_owned(),
                        add_plugin("", ConfigurationFormat::Toml, &entry).map_err(edit_failure)?,
                    )
                }
            };
            write_configuration(&path, &edited)?;
            if context.out.options().json {
                context.out.json(&PluginInConfigurationFile {
                    plugin: name,
                    configuration_file: display_name,
                })?;
            } else {
                context
                    .out
                    .raw_stdout(&format!("declared plugin {name} in {display_name}\n"));
            }
            Ok(())
        })
}

fn remove_command() -> Command {
    let name = arg::string("plugin").describe("Name of the plugin to remove");
    Command::new("remove")
        .describe("Remove a plugin from the configuration file")
        .inputs((name, configuration_flag()))
        .action(|context, (name, configuration), ()| {
            let Some(existing) = configuration_to_edit(&project_root()?, configuration)? else {
                return Err(CliError::new(
                    "CONFIGURATION_EDIT_FAILED",
                    format!(
                        "there is no configuration file, so it declares no plugin named \"{name}\""
                    ),
                )
                .exit_code(2));
            };
            let edited =
                remove_plugin(&existing.text, existing.format, name).map_err(edit_failure)?;
            write_configuration(&existing.path, &edited)?;
            if context.out.options().json {
                context.out.json(&PluginInConfigurationFile {
                    plugin: name.clone(),
                    configuration_file: existing.name,
                })?;
            } else {
                context
                    .out
                    .raw_stdout(&format!("removed plugin {name} from {}\n", existing.name));
            }
            Ok(())
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct PluginListing {
    name: String,
    component: String,
}

fn list_command() -> Command {
    Command::new("list")
        .describe("List the plugins that the configuration file declares")
        .inputs(configuration_flag())
        .action(|context, configuration: Option<&PathBuf>, ()| {
            let choice = configuration.map_or(ConfigurationChoice::DiscoverInProjectRoot, |path| {
                ConfigurationChoice::UseFile(path.clone())
            });
            let loaded = load_configuration(&NativeFileSystem, &project_root()?, &choice)
                .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))?;
            let listings: Vec<PluginListing> = loaded
                .iter()
                .flat_map(|loaded| &loaded.parsed.configuration.plugins)
                .map(|plugin| PluginListing {
                    name: plugin.name.value.clone(),
                    component: plugin.component.value.clone(),
                })
                .collect();
            if context.out.options().json {
                context.out.json(&listings)?;
            } else if listings.is_empty() {
                context.out.raw_stdout("no plugins\n");
            } else {
                let text: String = listings
                    .iter()
                    .map(|plugin| format!("{} {}\n", plugin.name, plugin.component))
                    .collect();
                context.out.raw_stdout(&text);
            }
            Ok(())
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct InspectedPlugin {
    plugin: String,
    rules: Vec<RuleListing>,
}

fn inspect_command() -> Command {
    let component = arg::path("component").describe("WebAssembly component file of the plugin");
    Command::new("inspect")
        .describe("Load a plugin component and list its rules with their subjects, script languages and codes")
        .inputs(component)
        .action(|context, component: &PathBuf, ()| {
            let plugins = load_plugins(
                &[ConfiguredPlugin::component(
                    component.clone(),
                    NO_PLUGIN_OPTIONS.to_owned(),
                )],
                &NativeFileSystem,
                &WasmtimeRuleProviderLoader::in_user_cache_directory(
                    PluginLimits::default(),
                    user_cache_directory_of(CACHE_APPLICATION_DIRECTORY),
                ),
            )
            .map_err(|error| operational_failure("PLUGIN_FAILED", error))?;
            let Some(name) = plugins.names().into_iter().next() else {
                return Err(operational_failure(
                    "PLUGIN_FAILED",
                    "the component declares no plugin",
                ));
            };
            let inspected = InspectedPlugin {
                plugin: name,
                rules: rule_listings_of(&plugins.declarations()).rules,
            };
            if context.out.options().json {
                context.out.json(&inspected)?;
            } else {
                let mut text = format!("plugin {}\n", inspected.plugin);
                for rule in &inspected.rules {
                    text.push('\n');
                    render_rule_listing(rule, RuleCodeDetail::SeverityAndGithubRejection, &mut text);
                }
                context.out.raw_stdout(&text);
            }
            Ok(())
        })
}

pub fn plugin_command() -> Command {
    group("plugin")
        .describe("List, install, inspect and remove plugins")
        .command(list_command())
        .command(install_command())
        .command(inspect_command())
        .command(remove_command())
}
