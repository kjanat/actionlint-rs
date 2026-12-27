use std::fs;
use std::path::Path;
use std::path::PathBuf;

use actionlint::EffectiveSettings;
use actionlint::LoadedConfiguration;
use actionlint::SettingOrigin;
use actionlint::check_configuration_file;
use actionlint::check_verdict;
use actionlint::configuration::CONFIGURATION_DIRECTORY;
use actionlint::configuration::CONFIGURATION_FILE_CANDIDATES;
use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::default_configuration_file_path;
use actionlint::configuration::duration_text;
use actionlint::configuration::editing::starter_configuration;
use actionlint::effective_settings;
use actionlint::project_root_of_the_working_directory;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::ReportOptions;
use actionlint::report_rendering::TerminalColors;
use actionlint::report_rendering::render_report;
use actionlint::resolved_lint_settings;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::Severity;
use actionlint_native_host_implementations::native_file_system::NativeFileSystem;
use actionlint_native_host_implementations::native_http_client::NativeHttpClient;
use actionlint_native_host_implementations::user_cache_directory::user_cache_directory_of;
use actionlint_project_model::host_ports::NetworkAccess;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_enablement::RuleState;
use actionlint_source_text::SourceId;
use actionlint_source_text::Span;
use fujo::CliError;
use fujo::Command;
use fujo::Output;
use fujo::flag;
use fujo::group;
use serde::Serialize;

use crate::check_command::exit_status_of;
use crate::check_error_help::check_error_help;
use crate::check_error_help::enforced_policy_error_message;
use crate::native_check_host::CACHE_APPLICATION_DIRECTORY;
use crate::native_check_host::HTTP_USER_AGENT;
use crate::operational_failure::operational_failure;
use crate::operational_failure::with_help;
use crate::project_input_flags::ProjectInputValues;
use crate::project_input_flags::command_line_settings;
use crate::project_input_flags::project_input_flags;
use crate::project_input_flags::with_downloaded_enforced_policies;

const PROJECT_ROOT: &str = ".";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectiveSettingListing {
    pub setting: String,
    pub value: String,
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectiveConfigurationListing {
    pub configuration_file: Option<String>,
    pub settings: Vec<EffectiveSettingListing>,
}

fn origin_label(settings: &EffectiveSettings, origin: SettingOrigin) -> String {
    match origin {
        SettingOrigin::BuiltInDefault => "default".to_owned(),
        SettingOrigin::CheckSettings => "command line".to_owned(),
        SettingOrigin::ConfigurationFile { span } => {
            origin_of_span(settings.configuration.as_ref(), span)
        }
    }
}

fn origin_of_span(loaded: Option<&LoadedConfiguration>, span: Span) -> String {
    loaded.map_or_else(
        || "default".to_owned(),
        |loaded| loaded.location_label(span),
    )
}

fn rule_state_text(state: RuleState) -> String {
    match state {
        RuleState::Enabled => "on".to_owned(),
        RuleState::EnabledWithSeverity(Severity::Information) => "info".to_owned(),
        RuleState::EnabledWithSeverity(Severity::Warning) => "warn".to_owned(),
        RuleState::EnabledWithSeverity(Severity::Error) => "error".to_owned(),
        RuleState::Disabled => "off".to_owned(),
    }
}

fn effective_listing(
    settings: &EffectiveSettings,
    declarations: &[RuleDeclaration],
) -> Result<EffectiveConfigurationListing, CliError> {
    let loaded = settings.configuration.as_ref();
    let mut listed = Vec::new();
    let mut push = |setting: &str, value: String, origin: String| {
        listed.push(EffectiveSettingListing {
            setting: setting.to_owned(),
            value,
            origin,
        });
    };
    push(
        "network.offline",
        (settings.network_access.value == NetworkAccess::Offline).to_string(),
        origin_label(settings, settings.network_access.origin),
    );
    push(
        "network.cache-directory",
        settings
            .cache_directory
            .value
            .as_ref()
            .map_or_else(|| "none".to_owned(), |path| path.display().to_string()),
        origin_label(settings, settings.cache_directory.origin),
    );
    push(
        "network.refetch-named-references-after",
        duration_text(settings.named_reference_freshness.value),
        origin_label(settings, settings.named_reference_freshness.origin),
    );
    push(
        "lint.remote-findings",
        settings.remote_findings.value.name().to_owned(),
        origin_label(settings, settings.remote_findings.origin),
    );
    for plugin in &settings.plugin_components {
        push(
            "plugins",
            plugin.value.reference.to_string(),
            origin_label(settings, plugin.origin),
        );
    }
    if let Some(loaded) = loaded {
        let selection = &loaded.parsed.configuration.file_selection;
        for include in selection.includes.iter().flatten() {
            push(
                "files.includes",
                include.value.clone(),
                loaded.location_label(include.span),
            );
        }
        for exclude in &selection.excludes {
            push(
                "files.excludes",
                exclude.value.clone(),
                loaded.location_label(exclude.span),
            );
        }
    }
    let lint =
        resolved_lint_settings(settings, SourceId::new(0), declarations).map_err(|error| {
            with_help(
                operational_failure("CONFIGURATION_FAILED", &error),
                check_error_help(&error),
            )
        })?;
    let mut rules: Vec<&str> = declarations
        .iter()
        .map(|declaration| declaration.id().as_str())
        .collect();
    rules.sort_unstable();
    for rule in rules {
        let Some(declaration) = declarations
            .iter()
            .find(|declaration| declaration.id().as_str() == rule)
        else {
            continue;
        };
        let id = declaration.id();
        push(
            &format!("lint.rules.{rule}"),
            rule_state_text(lint.enablement.state_of(id)),
            lint.rule_state_origins.get(id).map_or_else(
                || "default".to_owned(),
                |span| origin_of_span(loaded, *span),
            ),
        );
    }
    for (rule, code, state) in lint.enablement.configured_code_states() {
        push(
            &format!("lint.rules.{rule}/{code}"),
            rule_state_text(state),
            lint.code_state_origins
                .get(&(rule.clone(), code.clone()))
                .map_or_else(
                    || "default".to_owned(),
                    |span| origin_of_span(loaded, *span),
                ),
        );
    }
    if let Some(loaded) = loaded {
        for ignore in &loaded.parsed.configuration.ignores {
            push(
                "ignores",
                ignore.rule.value.clone(),
                loaded.location_label(ignore.declared_at),
            );
        }
    }
    Ok(EffectiveConfigurationListing {
        configuration_file: loaded.map(|loaded| loaded.source.name().to_owned()),
        settings: listed,
    })
}

fn render_effective_listing(listing: &EffectiveConfigurationListing) -> String {
    let mut text = format!(
        "configuration file: {}\n",
        listing.configuration_file.as_deref().unwrap_or("none")
    );
    for setting in &listing.settings {
        text.push_str(&format!(
            "{} = {} ({})\n",
            setting.setting, setting.value, setting.origin
        ));
    }
    text
}

fn current_settings(
    project: &ProjectInputValues<'_>,
    output: &Output,
) -> Result<EffectiveSettings, CliError> {
    let project_root = project_root_of_the_working_directory(&NativeFileSystem)
        .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))?;
    effective_settings(
        &NativeFileSystem,
        &project_root,
        &with_downloaded_enforced_policies(
            command_line_settings(project),
            &NativeHttpClient::new(HTTP_USER_AGENT),
            output,
        )
        .map_err(|error| {
            operational_failure(
                "CONFIGURATION_FAILED",
                enforced_policy_error_message(&error),
            )
        })?,
        user_cache_directory_of(CACHE_APPLICATION_DIRECTORY),
    )
    .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))
}

fn builtin_declarations() -> Result<Vec<RuleDeclaration>, CliError> {
    builtin_rule_set()
        .map(|rules| rules.declarations())
        .map_err(|error| operational_failure("INVALID_RULES", error))
}

fn show_command() -> Command {
    Command::new("show")
        .describe("Show the effective configuration of the current directory and the origin of each value")
        .inputs(project_input_flags())
        .action(|context, project: ProjectInputValues<'_>, ()| {
            let settings = current_settings(&project, context.out)?;
            let listing = effective_listing(&settings, &builtin_declarations()?)?;
            if context.out.options().json {
                context.out.json(&listing)?;
            } else {
                context.out.raw_stdout(&render_effective_listing(&listing));
            }
            Ok(())
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct NoConfigurationFile {
    configuration_file: (),
}

fn validate_command() -> Command {
    Command::new("validate")
        .describe("Validate the configuration file of the current directory")
        .inputs(project_input_flags())
        .action(|context, project: ProjectInputValues<'_>, ()| {
            let settings = current_settings(&project, context.out)?;
            let json = context.out.options().json;
            let checked =
                check_configuration_file(&settings, &builtin_declarations()?).map_err(|error| {
                    with_help(
                        operational_failure("CONFIGURATION_FAILED", &error),
                        check_error_help(&error),
                    )
                })?;
            let (Some(loaded), Some(checked)) = (&settings.configuration, checked) else {
                if json {
                    context.out.json(&NoConfigurationFile {
                        configuration_file: (),
                    })?;
                } else {
                    context.out.raw_stdout("no configuration file\n");
                }
                return Ok(());
            };
            let format = if json {
                ReportFormat::Json
            } else {
                ReportFormat::Text
            };
            let report = render_report(
                format,
                &[checked.view()],
                ReportOptions {
                    colors: TerminalColors::Disabled,
                    tool_version: env!("CARGO_PKG_VERSION"),
                    hidden_remote_findings: checked.hidden_remote_findings,
                },
            )
            .map_err(|error| operational_failure("REPORT_FAILED", error))?;
            context.out.raw_stdout(&report);
            if !json {
                let notes: String = checked
                    .analysis
                    .completeness
                    .reasons_for_incompleteness()
                    .iter()
                    .map(|reason| format!("note: {reason}\n"))
                    .collect();
                context.out.raw_stdout(&notes);
                if checked.analysis.diagnostics.is_empty() && notes.is_empty() {
                    context
                        .out
                        .raw_stdout(&format!("{} is valid\n", loaded.source.name()));
                }
            }
            context
                .out
                .set_exit_code(exit_status_of(check_verdict(std::slice::from_ref(
                    &checked,
                ))));
            Ok(())
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct WrittenConfigurationFile {
    configuration_file: String,
}

fn init_command() -> Command {
    let format = flag::string("format")
        .describe("Configuration format: toml, yaml, json or jsonc")
        .default("toml".to_owned())
        .default_description("toml");
    Command::new("init")
        .describe("Write a starter configuration to .github/actionlint.<format>")
        .inputs(format)
        .action(|context, format: &String, ()| {
            let format = configuration_format_named(format)?;
            let root = Path::new(PROJECT_ROOT);
            if let Some((existing, _)) = CONFIGURATION_FILE_CANDIDATES
                .iter()
                .find(|(candidate, _)| root.join(candidate).exists())
            {
                return Err(CliError::new(
                    "CONFIGURATION_EXISTS",
                    format!("{existing} already exists"),
                )
                .exit_code(2)
                .suggest("edit it, or remove it first"));
            }
            let path: PathBuf = root.join(default_configuration_file_path(format));
            fs::create_dir_all(root.join(CONFIGURATION_DIRECTORY))
                .and_then(|()| fs::write(&path, starter_configuration(format)))
                .map_err(|error| {
                    operational_failure(
                        "CONFIGURATION_WRITE_FAILED",
                        format!("{}: {error}", path.display()),
                    )
                })?;
            let written = WrittenConfigurationFile {
                configuration_file: default_configuration_file_path(format).to_owned(),
            };
            if context.out.options().json {
                context.out.json(&written)?;
            } else {
                context
                    .out
                    .raw_stdout(&format!("wrote {}\n", written.configuration_file));
            }
            Ok(())
        })
}

fn configuration_format_named(text: &str) -> Result<ConfigurationFormat, CliError> {
    ConfigurationFormat::parse_name(text).ok_or_else(|| {
        CliError::new(
            "INVALID_VALUE",
            format!("--format {text:?} is invalid: unknown configuration format {text:?}"),
        )
        .exit_code(2)
        .suggest("choose toml, yaml, json or jsonc")
    })
}

pub fn config_command() -> Command {
    group("config")
        .describe("Create, show and validate the configuration file")
        .command(init_command())
        .command(show_command())
        .command(validate_command())
}

#[cfg(test)]
mod tests {
    use actionlint::CheckSettings;
    use actionlint_project_model::hosts_without_effects::InMemoryFileSystem;

    use super::*;

    #[test]
    fn an_origin_is_shown_as_the_default_the_command_line_or_a_place_in_the_configuration_file() {
        let root = Path::new("repo");
        let without_a_file = InMemoryFileSystem::new().with_file("repo/.git/HEAD", "");
        let with_a_file = without_a_file.clone().with_file(
            "repo/.github/actionlint.yaml",
            "network: { cache-directory: cache, offline: true }\n",
        );
        let settings = |file_system: &InMemoryFileSystem| {
            effective_settings(
                file_system,
                root,
                &CheckSettings {
                    network_access: Some(NetworkAccess::Online),
                    ..CheckSettings::default()
                },
                None,
            )
            .unwrap()
        };
        let labels = |settings: &EffectiveSettings| {
            [
                settings.remote_findings.origin,
                settings.network_access.origin,
                settings.cache_directory.origin,
            ]
            .map(|origin| origin_label(settings, origin))
        };
        similar_asserts::assert_eq!(
            actual: [
                labels(&settings(&without_a_file)),
                labels(&settings(&with_a_file)),
            ],
            expected: [
                ["default", "command line", "default"],
                ["default", "command line", "repo/.github/actionlint.yaml:1:29"],
            ]
            .map(|labels| labels.map(str::to_owned)),
        );
    }
}
