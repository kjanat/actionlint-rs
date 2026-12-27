use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use actionlint_analysis::finding_completion::RemoteFindingVisibility;
use actionlint_analysis::rule_declarations::RuleDeclaration;
use actionlint_analysis::rule_enablement::RuleEnablement;
use actionlint_analysis::rule_enablement::RuleState;
use actionlint_analysis::rule_interface::Rule;
use actionlint_analysis::suppression::SuppressionPermission;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_loading::host_ports::DEFAULT_NAMED_REFERENCE_FRESHNESS;
use actionlint_project_loading::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::NamedReferenceFreshness;
use actionlint_project_loading::host_ports::NetworkAccess;
use actionlint_project_loading::host_ports::RemoteFileCachePolicy;
use actionlint_project_loading::host_ports::location_name;
use actionlint_project_loading::loading::locate_project_root;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::RunnerProvider;
use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleRuleLevel;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationSeverity;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerInventory;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowService;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_rules::BuiltinRuleInputs;
use actionlint_rules::RunnerSupport;
use actionlint_rules::RuntimeLifecycle;
use actionlint_rules::go_rule_names::GO_RULE_NAMES;

use crate::check::CheckError;
use crate::configuration::CONFIGURATION_FILE_CANDIDATES;
use crate::configuration::ConfigurationFormat;
use crate::configuration::FileSelection;
use crate::configuration::LocalActionSource;
use crate::configuration::NO_PLUGIN_OPTIONS;
use crate::configuration::ParsedConfigurationFile;
use crate::configuration::ResolvedLintSettings;
use crate::configuration::RuleOptions;
use crate::configuration::parse_configuration_file;
use crate::configuration::parse_runner_snapshot;
use crate::configuration::resolve_lint_settings;
use crate::enforced_lifecycle_policies::DownloadedPolicyDocuments;
use crate::enforced_lifecycle_policies::EnforcedLifecyclePolicyError;
use crate::enforced_lifecycle_policies::read_enforced_lifecycle_policies;
use crate::plugin_components::ConfiguredPlugin;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigurationChoice {
    DiscoverInProjectRoot,
    UseFile(PathBuf),
    NoConfiguration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckSettings {
    pub configuration: ConfigurationChoice,
    pub network_access: Option<NetworkAccess>,
    pub cache_directory: Option<PathBuf>,
    pub plugin_components: Vec<PathBuf>,
    pub remote_findings: Option<RemoteFindingVisibility>,
    pub runner_host_inputs: RunnerHostInputs,
    pub enforced_lifecycle_policy_files: Vec<PathBuf>,
    pub downloaded_enforced_lifecycle_policies: DownloadedPolicyDocuments,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunnerProviderChoice {
    #[default]
    GitHubRunnerLabels,
    RunnerInventorySnapshot,
}

/// The runner inputs that the Go implementation takes from `--as-of`, `--runner-as-of`,
/// `--runner-provider`, `--runner-scope` and `--runner-snapshot`. A project without a
/// `scope` reads the snapshot against its root path.
///
/// - [`runners.go`, lines 31 to 96][runner-flags]
/// - [`prepare.go`, lines 41 to 48][scope]
///
/// [runner-flags]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/cli/runners.go#L31-L96
/// [scope]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/runneracquisition/prepare.go#L41-L48
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunnerHostInputs {
    pub assessment_date: Option<CalendarDate>,
    pub target: RunnerTarget,
    pub provider: RunnerProviderChoice,
    pub scope: Option<String>,
    pub snapshot_text: Option<String>,
    pub service: Option<WorkflowService>,
}

/// Only the GitHub runner target has a runner provider here. Go fails a check of a job with
/// `runs-on` under another target that no plugin serves.
///
/// - [`prepare.go`, lines 49 to 92][providers]
///
/// [providers]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/runneracquisition/prepare.go#L49-L92
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RunnerTarget {
    #[default]
    GitHub,
    Other(String),
}

impl RunnerHostInputs {
    pub(crate) fn record_on(
        &self,
        builder: &mut ProjectBuilder,
        root: &Path,
    ) -> Result<(), CheckError> {
        if let Some(date) = self.assessment_date {
            builder.record_assessment_date(date);
        }
        let scope = self
            .scope
            .clone()
            .unwrap_or_else(|| root.display().to_string());
        let inventory = self
            .snapshot_text
            .as_deref()
            .map(|text| parse_runner_snapshot(text, &scope))
            .transpose()
            .map_err(CheckError::RunnerSnapshot)?;
        match self.provider {
            RunnerProviderChoice::GitHubRunnerLabels => {}
            RunnerProviderChoice::RunnerInventorySnapshot => {
                builder.record_runner_provider(RunnerProvider::RunnerInventory(
                    inventory.unwrap_or_else(|| RunnerInventory::missing(scope)),
                ));
            }
        }
        Ok(())
    }
}

impl Default for CheckSettings {
    fn default() -> Self {
        Self {
            configuration: ConfigurationChoice::DiscoverInProjectRoot,
            network_access: None,
            cache_directory: None,
            plugin_components: Vec::new(),
            remote_findings: None,
            runner_host_inputs: RunnerHostInputs::default(),
            enforced_lifecycle_policy_files: Vec::new(),
            downloaded_enforced_lifecycle_policies: DownloadedPolicyDocuments::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingOrigin {
    BuiltInDefault,
    ConfigurationFile { span: Span },
    CheckSettings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingValue<T> {
    pub value: T,
    pub origin: SettingOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedConfiguration {
    pub path: PathBuf,
    pub source: SourceText,
    pub parsed: ParsedConfigurationFile,
}

impl LoadedConfiguration {
    pub fn location_label(&self, span: Span) -> String {
        match self
            .source
            .line_column(span.start(), ColumnUnit::UnicodeScalarValues)
        {
            Some(position) => format!(
                "{}:{}:{}",
                self.source.name(),
                position.one_based_line,
                position.one_based_column
            ),
            None => self.source.name().to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveSettings {
    pub project_root: PathBuf,
    pub configuration: Option<LoadedConfiguration>,
    pub network_access: SettingValue<NetworkAccess>,
    pub cache_directory: SettingValue<Option<PathBuf>>,
    pub named_reference_freshness: SettingValue<Duration>,
    pub plugin_components: Vec<SettingValue<ConfiguredPlugin>>,
    pub remote_findings: SettingValue<RemoteFindingVisibility>,
    pub enforced_lifecycle_policies: Vec<LifecyclePolicy>,
}

impl EffectiveSettings {
    pub fn file_selection(&self) -> FileSelection {
        self.configuration
            .as_ref()
            .map(|loaded| loaded.parsed.configuration.file_selection.clone())
            .unwrap_or_default()
    }

    pub fn builtin_rule_inputs(
        &self,
        enablement: &RuleEnablement,
    ) -> Result<BuiltinRuleInputs, CheckError> {
        let runner_support_level = lifecycle_rule_level(enablement, RunnerSupport::METADATA.id)?;
        let runtime_lifecycle_level =
            lifecycle_rule_level(enablement, RuntimeLifecycle::METADATA.id)?;
        let Some(loaded) = &self.configuration else {
            return Ok(BuiltinRuleInputs {
                enforced_lifecycle_policies: self.enforced_lifecycle_policies.clone(),
                runner_support_level,
                runtime_lifecycle_level,
                ..BuiltinRuleInputs::default()
            });
        };
        let configuration = &loaded.parsed.configuration;
        Ok(BuiltinRuleInputs {
            repository_runner_labels: configuration.repository.runner_labels.clone(),
            repository_variables: configuration.repository.variables.clone(),
            repository_secrets: configuration.repository.secrets.clone(),
            job_timeout_limits: configuration
                .rule_settings
                .iter()
                .rev()
                .find_map(|setting| match &setting.options {
                    Some(RuleOptions::JobTimeout(limits)) => Some(*limits),
                    Some(
                        RuleOptions::ForbiddenSuppression(_)
                        | RuleOptions::MissingPermissions(_)
                        | RuleOptions::ExcessiveMacOsRunnerUsage(_),
                    )
                    | None => None,
                })
                .unwrap_or_default(),
            permission_requirement: configuration
                .rule_settings
                .iter()
                .rev()
                .find_map(|setting| match &setting.options {
                    Some(RuleOptions::MissingPermissions(requirement)) => Some(*requirement),
                    Some(
                        RuleOptions::ForbiddenSuppression(_)
                        | RuleOptions::JobTimeout(_)
                        | RuleOptions::ExcessiveMacOsRunnerUsage(_),
                    )
                    | None => None,
                })
                .unwrap_or_default(),
            repository_service: configuration.repository.service.clone(),
            lifecycle_policies: configuration.lifecycle_policies.clone(),
            enforced_lifecycle_policies: self.enforced_lifecycle_policies.clone(),
            mac_os_jobs_per_matrix_limit: configuration
                .rule_settings
                .iter()
                .rev()
                .find_map(|setting| match &setting.options {
                    Some(RuleOptions::ExcessiveMacOsRunnerUsage(limit)) => Some(*limit),
                    Some(
                        RuleOptions::ForbiddenSuppression(_)
                        | RuleOptions::JobTimeout(_)
                        | RuleOptions::MissingPermissions(_),
                    )
                    | None => None,
                })
                .unwrap_or_default(),
            runner_support_level,
            runtime_lifecycle_level,
            custom_shells: configuration.custom_shells(),
        })
    }

    pub fn custom_shells(&self) -> CustomShells {
        self.configuration
            .as_ref()
            .map(|loaded| loaded.parsed.configuration.custom_shells())
            .unwrap_or_default()
    }

    pub fn local_action_sources(&self) -> &[LocalActionSource] {
        self.configuration
            .as_ref()
            .map_or(&[], |loaded| &loaded.parsed.configuration.local_actions)
    }

    pub fn remote_file_cache_policy(&self) -> RemoteFileCachePolicy {
        RemoteFileCachePolicy {
            network_access: self.network_access.value,
            named_reference_freshness: NamedReferenceFreshness::RefetchAfter(
                self.named_reference_freshness.value,
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigurationLoadError {
    Unreadable(FileSystemError),
    NotAFile(PathBuf),
    UnknownFormat(PathBuf),
    TooLarge(PathBuf),
    EnforcedLifecyclePolicy(EnforcedLifecyclePolicyError),
}

impl fmt::Display for ConfigurationLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => {
                write!(formatter, "the configuration file cannot be read: {error}")
            }
            Self::NotAFile(path) => write!(
                formatter,
                "{}: the configuration file is not a regular file",
                path.display()
            ),
            Self::UnknownFormat(path) => write!(
                formatter,
                "{}: the configuration file name ends in none of .yaml, .yml, .json, .jsonc and .toml",
                path.display()
            ),
            Self::TooLarge(path) => write!(
                formatter,
                "{}: the configuration file is larger than 4 GiB",
                path.display()
            ),
            Self::EnforcedLifecyclePolicy(error) => error.fmt(formatter),
        }
    }
}

impl Error for ConfigurationLoadError {}

fn read_configuration(
    file_system: &dyn FileSystem,
    path: &Path,
    name: String,
    format: ConfigurationFormat,
) -> Result<LoadedConfiguration, ConfigurationLoadError> {
    let text = file_system
        .read_text_file(path)
        .map_err(ConfigurationLoadError::Unreadable)?;
    let source = SourceText::new(SourceId::new(0), name, text)
        .map_err(|_| ConfigurationLoadError::TooLarge(path.to_path_buf()))?;
    let parsed = parse_configuration_file(&source, format);
    Ok(LoadedConfiguration {
        path: path.to_path_buf(),
        source,
        parsed,
    })
}

pub fn load_configuration(
    file_system: &dyn FileSystem,
    project_root: &Path,
    choice: &ConfigurationChoice,
) -> Result<Option<LoadedConfiguration>, ConfigurationLoadError> {
    match choice {
        ConfigurationChoice::NoConfiguration => Ok(None),
        ConfigurationChoice::UseFile(path) => {
            let format = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(ConfigurationFormat::of_file_name)
                .ok_or_else(|| ConfigurationLoadError::UnknownFormat(path.clone()))?;
            read_configuration(
                file_system,
                path,
                path.to_string_lossy().into_owned(),
                format,
            )
            .map(Some)
        }
        ConfigurationChoice::DiscoverInProjectRoot => {
            let Some(located_project_root) = located_project_root_of(file_system, project_root)?
            else {
                return Ok(None);
            };
            for (candidate, format) in CONFIGURATION_FILE_CANDIDATES {
                let path = located_project_root.join(candidate);
                match file_system
                    .entry_kind(&path)
                    .map_err(ConfigurationLoadError::Unreadable)?
                {
                    None => {}
                    Some(EntryKindAfterFollowingLinks::File) => {
                        return read_configuration(
                            file_system,
                            &path,
                            location_name(&located_project_root, candidate),
                            format,
                        )
                        .map(Some);
                    }
                    Some(
                        EntryKindAfterFollowingLinks::Directory
                        | EntryKindAfterFollowingLinks::Other,
                    ) => {
                        return Err(ConfigurationLoadError::NotAFile(path));
                    }
                }
            }
            Ok(None)
        }
    }
}

fn located_project_root_of(
    file_system: &dyn FileSystem,
    start: &Path,
) -> Result<Option<PathBuf>, ConfigurationLoadError> {
    let working_directory = file_system.working_directory();
    locate_project_root(file_system, start, working_directory.as_deref())
        .map(|located| located.map(|located| located.root))
        .map_err(ConfigurationLoadError::Unreadable)
}

fn lifecycle_rule_level(
    enablement: &RuleEnablement,
    rule: &'static str,
) -> Result<LifecycleRuleLevel, CheckError> {
    let rule = RuleId::new(rule).map_err(CheckError::InvalidPolicyIdentifier)?;
    Ok(match enablement.state_of(&rule) {
        RuleState::Enabled => LifecycleRuleLevel::Default,
        RuleState::EnabledWithSeverity(severity) => LifecycleRuleLevel::Fixed(match severity {
            Severity::Information => NotificationSeverity::Information,
            Severity::Warning => NotificationSeverity::Warning,
            Severity::Error => NotificationSeverity::Error,
        }),
        RuleState::Disabled => LifecycleRuleLevel::Off,
    })
}

pub fn effective_settings(
    file_system: &dyn FileSystem,
    project_root: &Path,
    check_settings: &CheckSettings,
    platform_cache_directory: Option<PathBuf>,
) -> Result<EffectiveSettings, ConfigurationLoadError> {
    let configuration =
        load_configuration(file_system, project_root, &check_settings.configuration)?;
    let enforced_lifecycle_policies = read_enforced_lifecycle_policies(
        file_system,
        &check_settings.downloaded_enforced_lifecycle_policies,
        &check_settings.enforced_lifecycle_policy_files,
    )
    .map_err(ConfigurationLoadError::EnforcedLifecyclePolicy)?;
    let file = configuration
        .as_ref()
        .map(|loaded| &loaded.parsed.configuration);
    let network = file.map(|file| &file.network);
    let network_access = match (
        check_settings.network_access,
        network.and_then(|network| network.offline.as_ref()),
    ) {
        (Some(access), _) => SettingValue {
            value: access,
            origin: SettingOrigin::CheckSettings,
        },
        (None, Some(offline)) => SettingValue {
            value: if offline.value {
                NetworkAccess::Offline
            } else {
                NetworkAccess::Online
            },
            origin: SettingOrigin::ConfigurationFile { span: offline.span },
        },
        (None, None) => SettingValue {
            value: NetworkAccess::Online,
            origin: SettingOrigin::BuiltInDefault,
        },
    };
    let cache_directory = match (
        &check_settings.cache_directory,
        network.and_then(|network| network.cache_directory.as_ref()),
    ) {
        (Some(directory), _) => SettingValue {
            value: Some(directory.clone()),
            origin: SettingOrigin::CheckSettings,
        },
        (None, Some(directory)) => SettingValue {
            value: Some(project_root.join(&directory.value)),
            origin: SettingOrigin::ConfigurationFile {
                span: directory.span,
            },
        },
        (None, None) => SettingValue {
            value: platform_cache_directory,
            origin: SettingOrigin::BuiltInDefault,
        },
    };
    let named_reference_freshness = match network
        .and_then(|network| network.refetch_named_references_after.as_ref())
    {
        Some(freshness) => SettingValue {
            value: freshness.value,
            origin: SettingOrigin::ConfigurationFile {
                span: freshness.span,
            },
        },
        None => {
            let NamedReferenceFreshness::RefetchAfter(duration) = DEFAULT_NAMED_REFERENCE_FRESHNESS;
            SettingValue {
                value: duration,
                origin: SettingOrigin::BuiltInDefault,
            }
        }
    };
    let plugin_components = file
        .into_iter()
        .flat_map(|file| &file.plugins)
        .map(|plugin| SettingValue {
            value: ConfiguredPlugin::component(
                project_root.join(&plugin.component.value),
                plugin.options.clone(),
            ),
            origin: SettingOrigin::ConfigurationFile {
                span: plugin.component.span,
            },
        })
        .chain(
            check_settings
                .plugin_components
                .iter()
                .map(|path| SettingValue {
                    value: ConfiguredPlugin::component(path.clone(), NO_PLUGIN_OPTIONS.to_owned()),
                    origin: SettingOrigin::CheckSettings,
                }),
        )
        .collect();
    let remote_findings = match (
        check_settings.remote_findings,
        file.and_then(|file| file.remote_findings.as_ref()),
    ) {
        (Some(visibility), _) => SettingValue {
            value: visibility,
            origin: SettingOrigin::CheckSettings,
        },
        (None, Some(visibility)) => SettingValue {
            value: visibility.value,
            origin: SettingOrigin::ConfigurationFile {
                span: visibility.span,
            },
        },
        (None, None) => SettingValue {
            value: RemoteFindingVisibility::default(),
            origin: SettingOrigin::BuiltInDefault,
        },
    };
    Ok(EffectiveSettings {
        project_root: project_root.to_path_buf(),
        configuration,
        network_access,
        cache_directory,
        named_reference_freshness,
        plugin_components,
        remote_findings,
        enforced_lifecycle_policies,
    })
}

pub fn resolved_lint_settings(
    settings: &EffectiveSettings,
    configuration_source: SourceId,
    declarations: &[RuleDeclaration],
) -> Result<ResolvedLintSettings, CheckError> {
    let defaults = RuleEnablement::defaults_declared_by(declarations);
    Ok(match &settings.configuration {
        Some(loaded) => resolve_lint_settings(
            &loaded.parsed.configuration,
            configuration_source,
            declarations,
            GO_RULE_NAMES,
            &defaults,
        ),
        None => ResolvedLintSettings {
            enablement: defaults,
            permission: SuppressionPermission::Allowed,
            configured_ignores: Vec::new(),
            rule_state_origins: BTreeMap::new(),
            code_state_origins: BTreeMap::new(),
            problems: Vec::new(),
        },
    })
}
