use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use actionlint_analysis_engine::AnalysisReport;
use actionlint_builtin_rules::{
    BuiltinRuleInputs, RunnerSupport, RuntimeLifecycle, builtin_rule_set,
    builtin_rule_set_with_inputs,
};
use actionlint_configuration::{
    CONFIGURATION_FILE_CANDIDATES, ConfigurationFormat, ConfigurationProblem,
    ConfigurationProblemSeverity, FileSelection, LocalActionSource, NO_PLUGIN_OPTIONS,
    ParsedConfigurationFile, ResolvedLintSettings, RuleOptions, parse_configuration_file,
    parse_runner_snapshot, resolve_lint_settings,
};
use actionlint_diagnostic::{Completeness, Diagnostic, DiagnosticCode, Location, RuleId, Severity};
use actionlint_host_interfaces::{
    DEFAULT_NAMED_REFERENCE_FRESHNESS, EntryKindAfterFollowingLinks, FileSystem, FileSystemError,
    GitRepository, NamedReferenceFreshness, NetworkAccess, RemoteFileCachePolicy,
    RemoteRepositoryFiles,
};
use actionlint_plugin_registry::PluginReference;
use actionlint_project_discovery::{
    DiscoveredProject, DiscoveryError, LocatedProjectRoot, RequestedFileInProjectRoot,
    RequestedPathsInProjectRoot, discover_requested_paths, display_path_from_working_directory,
    lexically_normalized_path, locate_project_root,
};
use actionlint_project_model::cancellation::AnalysisCancellation;
use actionlint_project_model::runner_inventory_and_support_lifecycle::{
    CalendarDate, LifecyclePolicy, LifecycleRuleLevel, NotificationSeverity, RunnerInventory,
    WorkflowService,
};
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::{Project, ProjectBuilder, RepositoryFileScope, RunnerProvider};
use actionlint_rule_api::{Rule, RuleDeclaration};
use actionlint_source_text::{ColumnUnit, SourceId, SourceText, Span};
use actionlint_suppression_policy::{
    RemoteFindingVisibility, RepositoryRootInSourceNames, RuleEnablement, RuleState,
    SuppressionPolicy,
};
use actionlint_workflow_documents::model::JobKind;

#[cfg(not(target_arch = "wasm32"))]
use crate::check::load_plugins;
use crate::check::{
    AnalysisSettings, CheckError, CheckPlugins, CheckedProject, ConfiguredPlugin, PluginSupport,
    ProjectHosts, analyze_discovered_project,
};
use crate::configuration_messages::configuration_problem_wording;
use crate::enforced_lifecycle_policies::{
    DownloadedPolicyDocuments, EnforcedLifecyclePolicyError, read_enforced_lifecycle_policies,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigurationChoice {
    DiscoverInProjectRoot,
    UseFile(PathBuf),
    NoConfiguration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLineSettings {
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

fn selects_a_runner(project: &Project) -> bool {
    project
        .documents()
        .iter()
        .filter_map(|document| document.workflow())
        .flat_map(|workflow| workflow.jobs.iter().flat_map(|jobs| &jobs.jobs))
        .any(|job| match &job.kind {
            JobKind::StepRunning(job) => job.runs_on.is_some(),
            JobKind::ReusableWorkflowCall(_) => false,
        })
}

impl RunnerHostInputs {
    fn record_on(&self, builder: &mut ProjectBuilder, root: &Path) -> Result<(), CheckError> {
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

impl Default for CommandLineSettings {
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
    CommandLine,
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
    pub fn origin_label(&self, origin: SettingOrigin) -> String {
        match origin {
            SettingOrigin::BuiltInDefault => "default".to_owned(),
            SettingOrigin::CommandLine => "command line".to_owned(),
            SettingOrigin::ConfigurationFile { span } => self.location_label(span),
        }
    }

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

    pub fn origin_label(&self, origin: SettingOrigin) -> String {
        match (&self.configuration, origin) {
            (Some(loaded), origin) => loaded.origin_label(origin),
            (None, SettingOrigin::CommandLine) => "command line".to_owned(),
            (None, SettingOrigin::BuiltInDefault | SettingOrigin::ConfigurationFile { .. }) => {
                "default".to_owned()
            }
        }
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

const CURRENT_DIRECTORY: &str = ".";

fn display_name(root: &Path, relative: &str) -> String {
    if root
        .components()
        .all(|component| component == std::path::Component::CurDir)
    {
        relative.to_owned()
    } else {
        root.join(relative).to_string_lossy().into_owned()
    }
}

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
                            display_name(&located_project_root, candidate),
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

pub const CONFIGURATION_VARIABLE: &str = "ACTIONLINT_CONFIG";

/// A flag wins over `ACTIONLINT_CONFIG`.
///
/// - [`config.md`, lines 19 and 20][configuration-variable]
///
/// [configuration-variable]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L19-L20
pub fn configuration_choice_with_variable(
    flag_choice: ConfigurationChoice,
    configuration_variable: Option<&str>,
) -> ConfigurationChoice {
    match (flag_choice, configuration_variable) {
        (ConfigurationChoice::DiscoverInProjectRoot, Some(path)) if !path.is_empty() => {
            ConfigurationChoice::UseFile(PathBuf::from(path))
        }
        (choice, _) => choice,
    }
}

pub fn effective_settings(
    file_system: &dyn FileSystem,
    project_root: &Path,
    command_line: &CommandLineSettings,
    platform_cache_directory: Option<PathBuf>,
) -> Result<EffectiveSettings, ConfigurationLoadError> {
    let configuration = load_configuration(file_system, project_root, &command_line.configuration)?;
    let enforced_lifecycle_policies = read_enforced_lifecycle_policies(
        file_system,
        &command_line.downloaded_enforced_lifecycle_policies,
        &command_line.enforced_lifecycle_policy_files,
    )
    .map_err(ConfigurationLoadError::EnforcedLifecyclePolicy)?;
    let file = configuration
        .as_ref()
        .map(|loaded| &loaded.parsed.configuration);
    let network = file.map(|file| &file.network);
    let network_access = match (
        command_line.network_access,
        network.and_then(|network| network.offline.as_ref()),
    ) {
        (Some(access), _) => SettingValue {
            value: access,
            origin: SettingOrigin::CommandLine,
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
        &command_line.cache_directory,
        network.and_then(|network| network.cache_directory.as_ref()),
    ) {
        (Some(directory), _) => SettingValue {
            value: Some(directory.clone()),
            origin: SettingOrigin::CommandLine,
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
            command_line
                .plugin_components
                .iter()
                .map(|path| SettingValue {
                    value: ConfiguredPlugin::component(path.clone(), NO_PLUGIN_OPTIONS.to_owned()),
                    origin: SettingOrigin::CommandLine,
                }),
        )
        .collect();
    let remote_findings = match (
        command_line.remote_findings,
        file.and_then(|file| file.remote_findings.as_ref()),
    ) {
        (Some(visibility), _) => SettingValue {
            value: visibility,
            origin: SettingOrigin::CommandLine,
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
            &defaults,
        ),
        None => ResolvedLintSettings {
            enablement: defaults,
            permission: actionlint_suppression_policy::SuppressionPermission::Allowed,
            configured_ignores: Vec::new(),
            rule_state_origins: std::collections::BTreeMap::new(),
            code_state_origins: std::collections::BTreeMap::new(),
            problems: Vec::new(),
        },
    })
}

pub struct CheckEnvironment<'host> {
    pub file_system: &'host dyn FileSystem,
    pub git: &'host dyn GitRepository,
    pub platform_cache_directory: Option<PathBuf>,
    pub remote_files: &'host dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles>,
    pub plugins: PluginSupport,
    pub repository_file_scope: RepositoryFileScope,
}

const CONFIGURATION_RULE: &str = "configuration";

fn configuration_diagnostics(
    problems: &[ConfigurationProblem],
    source: SourceId,
) -> Result<(Vec<Diagnostic>, Completeness), CheckError> {
    let rule = RuleId::new(CONFIGURATION_RULE).map_err(CheckError::InvalidPolicyIdentifier)?;
    let mut diagnostics = Vec::new();
    let mut completeness = Completeness::complete();
    for problem in problems {
        let wording = configuration_problem_wording(&problem.kind);
        let severity = match problem.kind.severity() {
            ConfigurationProblemSeverity::UnsupportedSetting => {
                completeness = completeness.combined_with(Completeness::incomplete_at(
                    wording.statement().to_owned(),
                    Location {
                        source,
                        span: problem.span,
                    },
                ));
                continue;
            }
            ConfigurationProblemSeverity::Warning => Severity::Warning,
            ConfigurationProblemSeverity::Error => Severity::Error,
        };
        let code = DiagnosticCode::new(problem.kind.code())
            .map_err(CheckError::InvalidPolicyIdentifier)?;
        diagnostics.push(Diagnostic::new(
            rule.clone(),
            code,
            severity,
            Location {
                source,
                span: problem.span,
            },
            wording,
        ));
    }
    Ok((diagnostics, completeness))
}

pub fn check_configuration_file(
    settings: &EffectiveSettings,
    declarations: &[RuleDeclaration],
) -> Result<Option<CheckedProject>, CheckError> {
    let Some(loaded) = &settings.configuration else {
        return Ok(None);
    };
    let mut builder = ProjectBuilder::new();
    let source = builder
        .add_source(loaded.source.name(), loaded.source.text())
        .map_err(|error| {
            CheckError::Discovery(DiscoveryError::Project {
                path: loaded.path.clone(),
                error,
            })
        })?;
    let lint = resolved_lint_settings(settings, source, declarations)?;
    let mut problems = loaded.parsed.problems.clone();
    problems.extend(lint.problems);
    let (diagnostics, completeness) = configuration_diagnostics(&problems, source)?;
    Ok(Some(CheckedProject {
        project: builder.build(),
        analysis: AnalysisReport::new(completeness).with_diagnostics(diagnostics),
        plugin_failures: Vec::new(),
        unavailable_plugins: Vec::new(),
        hidden_remote_findings: 0,
        cache_directory: settings.cache_directory.value.clone(),
    }))
}

pub(crate) struct ProjectInput {
    pub(crate) root: PathBuf,
    pub(crate) requested: RequestedPathsInProjectRoot,
}

fn entry_kind_of_input(
    file_system: &dyn FileSystem,
    path: &Path,
    spelled_path: &Path,
) -> Result<EntryKindAfterFollowingLinks, CheckError> {
    file_system
        .entry_kind(path)
        .map_err(|error| CheckError::Discovery(DiscoveryError::FileSystem(error)))?
        .ok_or_else(|| {
            CheckError::Discovery(DiscoveryError::PathNotFound(spelled_path.to_path_buf()))
        })
}

fn file_name_of_input<'path>(
    path: &'path Path,
    spelled_path: &Path,
) -> Result<&'path str, CheckError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            CheckError::Discovery(DiscoveryError::PathIsNotUtf8(spelled_path.to_path_buf()))
        })
}

struct ProjectInputWithRootIdentity {
    root_with_symbolic_links_resolved: PathBuf,
    input: ProjectInput,
}

fn input_path_in_working_directory(working_directory: Option<&Path>, path: &Path) -> PathBuf {
    match working_directory {
        Some(directory) => lexically_normalized_path(&directory.join(path)),
        None => lexically_normalized_path(path),
    }
}

fn displayed_root(working_directory: Option<&Path>, root: &Path) -> PathBuf {
    match working_directory {
        Some(directory) => display_path_from_working_directory(directory, root),
        None => root.to_path_buf(),
    }
}

pub(crate) fn project_inputs_in_located_roots(
    file_system: &dyn FileSystem,
    paths: &[PathBuf],
) -> Result<Vec<ProjectInput>, CheckError> {
    let working_directory = file_system.working_directory();
    let working_directory = working_directory.as_deref();
    let current_directory_input = [PathBuf::from(CURRENT_DIRECTORY)];
    let paths = if paths.is_empty() {
        &current_directory_input[..]
    } else {
        paths
    };
    let mut roots: Vec<ProjectInputWithRootIdentity> = Vec::new();
    for spelled_path in paths {
        let path = input_path_in_working_directory(working_directory, spelled_path);
        let is_directory = entry_kind_of_input(file_system, &path, spelled_path)?
            == EntryKindAfterFollowingLinks::Directory;
        let searched_directory = if is_directory {
            path.as_path()
        } else {
            path.parent().unwrap_or(Path::new(CURRENT_DIRECTORY))
        };
        let located = locate_project_root(file_system, searched_directory, working_directory)
            .map_err(|error| CheckError::Discovery(DiscoveryError::FileSystem(error)))?;
        let located = located.unwrap_or_else(|| LocatedProjectRoot {
            root: lexically_normalized_path(searched_directory),
            searched_directory_inside_root: String::new(),
        });
        let root_with_symbolic_links_resolved = file_system
            .path_with_symbolic_links_resolved(&located.root)
            .map_err(|error| CheckError::Discovery(DiscoveryError::FileSystem(error)))?;
        let index = match roots.iter().position(|known| {
            known.root_with_symbolic_links_resolved == root_with_symbolic_links_resolved
        }) {
            Some(index) => index,
            None => {
                roots.push(ProjectInputWithRootIdentity {
                    root_with_symbolic_links_resolved,
                    input: ProjectInput {
                        root: displayed_root(working_directory, &located.root),
                        requested: RequestedPathsInProjectRoot::default(),
                    },
                });
                roots.len() - 1
            }
        };
        let input = &mut roots[index].input;
        if is_directory {
            input
                .requested
                .directories
                .push(located.searched_directory_inside_root);
        } else {
            let repository_path =
                located.repository_path_of_entry(file_name_of_input(&path, spelled_path)?);
            input.requested.files.push(RequestedFileInProjectRoot {
                location: PathBuf::from(display_name(&input.root, &repository_path)),
                repository_path,
            });
        }
    }
    Ok(roots.into_iter().map(|root| root.input).collect())
}

pub fn project_root_of_the_working_directory(
    file_system: &dyn FileSystem,
) -> Result<PathBuf, CheckError> {
    let inputs = project_inputs_in_located_roots(file_system, &[])?;
    Ok(inputs
        .into_iter()
        .next()
        .map_or_else(|| PathBuf::from(CURRENT_DIRECTORY), |input| input.root))
}

pub fn check_paths_with_configuration(
    environment: &CheckEnvironment<'_>,
    paths: &[PathBuf],
    command_line: &CommandLineSettings,
) -> Result<Vec<CheckedProject>, CheckError> {
    check_paths_with_configuration_until_cancelled(
        environment,
        paths,
        command_line,
        &AnalysisCancellation::never_cancelled(),
    )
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

pub fn check_paths_with_configuration_until_cancelled(
    environment: &CheckEnvironment<'_>,
    paths: &[PathBuf],
    command_line: &CommandLineSettings,
    cancellation: &AnalysisCancellation,
) -> Result<Vec<CheckedProject>, CheckError> {
    let mut checked = Vec::new();
    for input in project_inputs_in_located_roots(environment.file_system, paths)? {
        let settings = effective_settings(
            environment.file_system,
            &input.root,
            command_line,
            environment.platform_cache_directory.clone(),
        )
        .map_err(CheckError::Configuration)?;
        let builtin_declarations = builtin_rule_set()
            .map_err(CheckError::InvalidBuiltinRules)?
            .declarations();
        let selection = settings.file_selection();
        let mut project: DiscoveredProject = discover_requested_paths(
            environment.file_system,
            environment.git,
            &input.root,
            &input.requested,
            &|path| selection.selects(path),
            cancellation,
        )
        .map_err(CheckError::of_discovery)?;
        command_line
            .runner_host_inputs
            .record_on(project.builder_mut(), &input.root)?;
        for source in settings.local_action_sources() {
            project.builder_mut().record_local_action_source(
                source.action_directory.value.clone(),
                source.source_directory.value.clone(),
            );
        }
        let configuration_source = match &settings.configuration {
            Some(loaded) => Some(
                project
                    .builder_mut()
                    .add_source(loaded.source.name(), loaded.source.text())
                    .map_err(|error| {
                        CheckError::Discovery(DiscoveryError::Project {
                            path: loaded.path.clone(),
                            error,
                        })
                    })?,
            ),
            None => None,
        };
        let configured_plugins: Vec<ConfiguredPlugin> = settings
            .plugin_components
            .iter()
            .map(|plugin| plugin.value.clone())
            .collect();
        let plugin_references: Vec<PluginReference> = configured_plugins
            .iter()
            .map(|plugin| plugin.reference.clone())
            .collect();
        let cache_directory = settings
            .cache_directory
            .value
            .clone()
            .ok_or(CheckError::NoCacheDirectory)?;
        let plugins = match &environment.plugins {
            #[cfg(not(target_arch = "wasm32"))]
            PluginSupport::RunComponents(runtime) => load_plugins(&configured_plugins, runtime)?,
            PluginSupport::ReportConfiguredPluginsAsUnavailable => {
                CheckPlugins::unavailable(&plugin_references)
            }
        };
        let mut declarations = builtin_declarations;
        declarations.extend(plugins.declarations());
        let source = configuration_source.unwrap_or(SourceId::new(0));
        let lint = resolved_lint_settings(&settings, source, &declarations)?;
        let mut rule_inputs = settings.builtin_rule_inputs(&lint.enablement)?;
        if let Some(service) = &command_line.runner_host_inputs.service {
            rule_inputs.repository_service = service.clone();
        }
        let rules =
            builtin_rule_set_with_inputs(rule_inputs).map_err(CheckError::InvalidBuiltinRules)?;
        let mut problems: Vec<ConfigurationProblem> = settings
            .configuration
            .as_ref()
            .map(|loaded| loaded.parsed.problems.clone())
            .unwrap_or_default();
        problems.extend(lint.problems.iter().cloned());
        let (configuration_diagnostics, configuration_completeness) =
            configuration_diagnostics(&problems, source)?;
        let root_in_names = if input
            .root
            .components()
            .all(|component| component == std::path::Component::CurDir)
        {
            RepositoryRootInSourceNames::SourceNamesAreRepositoryPaths
        } else {
            RepositoryRootInSourceNames::SourceNamesStartWith(
                input.root.to_string_lossy().into_owned(),
            )
        };
        let policy = SuppressionPolicy {
            enablement: lint.enablement,
            configured_ignores: lint.configured_ignores,
            permission: lint.permission,
            repository_root_in_source_names: root_in_names,
            remote_findings: settings.remote_findings.value,
            ..SuppressionPolicy::default()
        };
        let remote =
            (environment.remote_files)(settings.remote_file_cache_policy(), &cache_directory);
        let custom_shells = settings.custom_shells();
        let mut project_result = analyze_discovered_project(
            project,
            ProjectHosts {
                file_system: environment.file_system,
                git: environment.git,
                remote: remote.as_ref(),
                repository_file_scope: environment.repository_file_scope,
            },
            AnalysisSettings {
                rules: &rules,
                declarations: &declarations,
                policy: &policy,
                plugins: &plugins,
                custom_shells: &custom_shells,
                configuration_completeness,
            },
            cancellation,
        )?;
        if let RunnerTarget::Other(target) = &command_line.runner_host_inputs.target
            && selects_a_runner(&project_result.project)
        {
            return Err(CheckError::NoRunnerProviderForTarget {
                target: target.clone(),
            });
        }
        project_result
            .analysis
            .diagnostics
            .extend(configuration_diagnostics);
        project_result.cache_directory = Some(cache_directory);
        checked.push(project_result);
    }
    Ok(checked)
}
