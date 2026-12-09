use std::fs;
use std::path::{Path, PathBuf};

use actionlint::configuration::{
    CONFIGURATION_DIRECTORY, CONFIGURATION_FILE_CANDIDATES, ConfigurationFormat,
    ConfigurationProblem, ConfigurationProblemSeverity, default_configuration_file_path,
    duration_text,
};
use actionlint::configuration_editing::starter_configuration;
use actionlint::diagnostic::Severity;
use actionlint::rule_api::RuleDeclaration;
use actionlint::source_text::SourceId;
use actionlint::{
    EffectiveSettings, LoadedConfiguration, NativeFileSystem, NetworkAccess, RuleState,
    builtin_rule_set, configuration_problem_message, default_cache_directory, effective_settings,
    resolved_lint_settings,
};
use actionlint_language_server::severity_name;
use fujo::{CliError, Command, flag, group};
use serde::Serialize;

use crate::operational_failure::operational_failure;
use crate::project_input_flags::{ProjectInputValues, command_line_settings, project_input_flags};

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

fn origin_of_span(
    loaded: Option<&LoadedConfiguration>,
    span: actionlint::source_text::Span,
) -> String {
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
        settings.origin_label(settings.network_access.origin),
    );
    push(
        "network.cache-directory",
        settings
            .cache_directory
            .value
            .as_ref()
            .map_or_else(|| "none".to_owned(), |path| path.display().to_string()),
        settings.origin_label(settings.cache_directory.origin),
    );
    push(
        "network.refetch-named-references-after",
        duration_text(settings.named_reference_freshness.value),
        settings.origin_label(settings.named_reference_freshness.origin),
    );
    push(
        "lint.remote-findings",
        settings.remote_findings.value.name().to_owned(),
        settings.origin_label(settings.remote_findings.origin),
    );
    for plugin in &settings.plugin_components {
        push(
            "plugins",
            plugin.value.display().to_string(),
            settings.origin_label(plugin.origin),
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
    let lint = resolved_lint_settings(settings, SourceId::new(0), declarations)
        .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))?;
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

fn current_settings(project: &ProjectInputValues<'_>) -> Result<EffectiveSettings, CliError> {
    effective_settings(
        &NativeFileSystem,
        Path::new(PROJECT_ROOT),
        &command_line_settings(project),
        default_cache_directory(),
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
            let settings = current_settings(&project)?;
            let listing = effective_listing(&settings, &builtin_declarations()?)?;
            if context.out.options().json {
                context.out.json(&listing)?;
            } else {
                context.out.raw_stdout(&render_effective_listing(&listing));
            }
            Ok(())
        })
}

fn problem_severity(problem: &ConfigurationProblem) -> &'static str {
    match problem.kind.severity() {
        ConfigurationProblemSeverity::Error => severity_name(Severity::Error),
        ConfigurationProblemSeverity::Warning => severity_name(Severity::Warning),
        ConfigurationProblemSeverity::UnsupportedSetting => "note",
    }
}

fn validate_command() -> Command {
    Command::new("validate")
        .describe("Validate the configuration file of the current directory")
        .inputs(project_input_flags())
        .action(|context, project: ProjectInputValues<'_>, ()| {
            let settings = current_settings(&project)?;
            let Some(loaded) = &settings.configuration else {
                context.out.raw_stdout("no configuration file\n");
                return Ok(());
            };
            let lint =
                resolved_lint_settings(&settings, SourceId::new(0), &builtin_declarations()?)
                    .map_err(|error| operational_failure("CONFIGURATION_FAILED", error))?;
            let problems: Vec<&ConfigurationProblem> = loaded
                .parsed
                .problems
                .iter()
                .chain(&lint.problems)
                .collect();
            let mut text = String::new();
            for problem in &problems {
                text.push_str(&format!(
                    "{}: {}: {} [configuration/{}]\n",
                    loaded.location_label(problem.span),
                    problem_severity(problem),
                    configuration_problem_message(&problem.kind),
                    problem.kind.code()
                ));
            }
            if problems.is_empty() {
                text.push_str(&format!("{} is valid\n", loaded.source.name()));
            }
            context.out.raw_stdout(&text);
            let failed = problems
                .iter()
                .any(|problem| problem.kind.severity() == ConfigurationProblemSeverity::Error);
            context.out.set_exit_code(i32::from(failed));
            Ok(())
        })
}

fn init_command() -> Command {
    let format = flag::parse::<ConfigurationFormatName>("format")
        .describe("Configuration format: toml, yaml, json or jsonc")
        .default(ConfigurationFormatName(ConfigurationFormat::Toml))
        .default_description("toml");
    Command::new("init")
        .describe("Write a starter configuration to .github/actionlint.<format>")
        .inputs(format)
        .action(|context, format: &ConfigurationFormatName, ()| {
            let root = Path::new(PROJECT_ROOT);
            if let Some((existing, _)) = CONFIGURATION_FILE_CANDIDATES
                .iter()
                .find(|(candidate, _)| root.join(candidate).exists())
            {
                return Err(CliError::new(
                    "CONFIGURATION_EXISTS",
                    format!("{existing} already exists; edit it, or remove it first"),
                )
                .exit_code(2));
            }
            let path: PathBuf = root.join(default_configuration_file_path(format.0));
            fs::create_dir_all(root.join(CONFIGURATION_DIRECTORY))
                .and_then(|()| fs::write(&path, starter_configuration(format.0)))
                .map_err(|error| {
                    operational_failure(
                        "CONFIGURATION_WRITE_FAILED",
                        format!("{}: {error}", path.display()),
                    )
                })?;
            context.out.raw_stdout(&format!(
                "wrote {}\n",
                default_configuration_file_path(format.0)
            ));
            Ok(())
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigurationFormatName(pub ConfigurationFormat);

impl std::str::FromStr for ConfigurationFormatName {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        ConfigurationFormat::parse_name(text)
            .map(Self)
            .ok_or_else(|| {
                format!("unknown configuration format {text:?}; choose toml, yaml, json or jsonc")
            })
    }
}

pub fn config_command() -> Command {
    group("config")
        .describe("Create, show and validate the configuration file")
        .command(init_command())
        .command(show_command())
        .command(validate_command())
}
