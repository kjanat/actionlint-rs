use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use actionlint_builtin_rules::{builtin_rule_enablement, builtin_rule_set};
use actionlint_configuration::{
    CONFIGURATION_FILE_CANDIDATES, ConfigurationFormat, ConfigurationProblem,
    ConfigurationProblemSeverity, FileSelection, ParsedConfigurationFile, ResolvedLintSettings,
    parse_configuration_file, resolve_lint_settings,
};
use actionlint_diagnostic::{Completeness, Diagnostic, DiagnosticCode, Location, RuleId, Severity};
use actionlint_host_interfaces::{
    FileSystem, FileSystemEntryKind, FileSystemError, GitRepository, RemoteRepositoryFiles,
};
use actionlint_plugin_host::PluginLimits;
use actionlint_plugin_registry::PluginReference;
use actionlint_project_discovery::{
    DiscoveredProject, DiscoveryError, discover_directory_selecting, discover_files,
};
use actionlint_reference_resolution::{
    DEFAULT_NAMED_REFERENCE_FRESHNESS, NamedReferenceFreshness, NetworkAccess,
    RemoteFileCachePolicy,
};
use actionlint_rule_api::RuleDeclaration;
use actionlint_source_text::{ColumnUnit, SourceId, SourceText, Span};
use actionlint_suppression_policy::{RepositoryRootInSourceNames, SuppressionPolicy};

use crate::check::{
    AnalysisSettings, CheckError, CheckedProject, analyze_discovered_project, load_plugins,
};
use crate::configuration_messages::configuration_problem_message;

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
}

impl Default for CommandLineSettings {
    fn default() -> Self {
        Self {
            configuration: ConfigurationChoice::DiscoverInProjectRoot,
            network_access: None,
            cache_directory: None,
            plugin_components: Vec::new(),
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
    pub plugin_components: Vec<SettingValue<PathBuf>>,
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
            for (candidate, format) in CONFIGURATION_FILE_CANDIDATES {
                let path = project_root.join(candidate);
                match file_system
                    .entry_kind(&path)
                    .map_err(ConfigurationLoadError::Unreadable)?
                {
                    None => {}
                    Some(FileSystemEntryKind::File) => {
                        return read_configuration(
                            file_system,
                            &path,
                            display_name(project_root, candidate),
                            format,
                        )
                        .map(Some);
                    }
                    Some(FileSystemEntryKind::Directory | FileSystemEntryKind::Other) => {
                        return Err(ConfigurationLoadError::NotAFile(path));
                    }
                }
            }
            Ok(None)
        }
    }
}

pub fn effective_settings(
    file_system: &dyn FileSystem,
    project_root: &Path,
    command_line: &CommandLineSettings,
    platform_cache_directory: Option<PathBuf>,
) -> Result<EffectiveSettings, ConfigurationLoadError> {
    let configuration = load_configuration(file_system, project_root, &command_line.configuration)?;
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
            value: project_root.join(&plugin.component.value),
            origin: SettingOrigin::ConfigurationFile {
                span: plugin.component.span,
            },
        })
        .chain(
            command_line
                .plugin_components
                .iter()
                .map(|path| SettingValue {
                    value: path.clone(),
                    origin: SettingOrigin::CommandLine,
                }),
        )
        .collect();
    Ok(EffectiveSettings {
        project_root: project_root.to_path_buf(),
        configuration,
        network_access,
        cache_directory,
        named_reference_freshness,
        plugin_components,
    })
}

pub fn resolved_lint_settings(
    settings: &EffectiveSettings,
    configuration_source: SourceId,
    declarations: &[RuleDeclaration],
) -> Result<ResolvedLintSettings, CheckError> {
    let defaults = builtin_rule_enablement().map_err(CheckError::InvalidPolicyIdentifier)?;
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
            problems: Vec::new(),
        },
    })
}

pub struct CheckEnvironment<'host> {
    pub file_system: &'host dyn FileSystem,
    pub git: &'host dyn GitRepository,
    pub platform_cache_directory: Option<PathBuf>,
    pub remote_files: &'host dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles>,
    pub plugin_limits: PluginLimits,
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
        let message = configuration_problem_message(&problem.kind);
        let severity = match problem.kind.severity() {
            ConfigurationProblemSeverity::UnsupportedSetting => {
                completeness = completeness.combined_with(Completeness::incomplete(message));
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
            message,
        ));
    }
    Ok((diagnostics, completeness))
}

struct ProjectInput {
    root: PathBuf,
    discovery: ProjectDiscovery,
}

enum ProjectDiscovery {
    Directory,
    NamedFiles(Vec<PathBuf>),
}

fn project_inputs(
    file_system: &dyn FileSystem,
    paths: &[PathBuf],
) -> Result<Vec<ProjectInput>, CheckError> {
    let current_directory = [PathBuf::from(CURRENT_DIRECTORY)];
    let paths = if paths.is_empty() {
        &current_directory[..]
    } else {
        paths
    };
    let mut inputs = Vec::new();
    let mut files = Vec::new();
    for path in paths {
        let kind = file_system
            .entry_kind(path)
            .map_err(|error| CheckError::Discovery(DiscoveryError::FileSystem(error)))?;
        if kind == Some(FileSystemEntryKind::Directory) {
            inputs.push(ProjectInput {
                root: path.clone(),
                discovery: ProjectDiscovery::Directory,
            });
        } else {
            files.push(path.clone());
        }
    }
    if !files.is_empty() {
        inputs.push(ProjectInput {
            root: PathBuf::from(CURRENT_DIRECTORY),
            discovery: ProjectDiscovery::NamedFiles(files),
        });
    }
    Ok(inputs)
}

pub fn check_paths_with_configuration(
    environment: &CheckEnvironment<'_>,
    paths: &[PathBuf],
    command_line: &CommandLineSettings,
) -> Result<Vec<CheckedProject>, CheckError> {
    let rules = builtin_rule_set().map_err(CheckError::InvalidBuiltinRules)?;
    let mut checked = Vec::new();
    for input in project_inputs(environment.file_system, paths)? {
        let settings = effective_settings(
            environment.file_system,
            &input.root,
            command_line,
            environment.platform_cache_directory.clone(),
        )
        .map_err(CheckError::Configuration)?;
        let selection = settings.file_selection();
        let mut project: DiscoveredProject = match &input.discovery {
            ProjectDiscovery::Directory => discover_directory_selecting(
                environment.file_system,
                environment.git,
                &input.root,
                &|path| selection.selects(path),
            ),
            ProjectDiscovery::NamedFiles(files) => {
                discover_files(environment.file_system, environment.git, &input.root, files)
            }
        }
        .map_err(CheckError::Discovery)?;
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
        let plugin_references: Vec<PluginReference> = settings
            .plugin_components
            .iter()
            .map(|component| PluginReference::LocalComponentFile {
                path: component.value.clone(),
            })
            .collect();
        let cache_directory = settings
            .cache_directory
            .value
            .clone()
            .ok_or(CheckError::NoCacheDirectory)?;
        let plugins = load_plugins(
            &plugin_references,
            &cache_directory,
            environment.plugin_limits,
        )?;
        let mut declarations = rules.declarations();
        declarations.extend(plugins.declarations());
        let source = configuration_source.unwrap_or(SourceId::new(0));
        let lint = resolved_lint_settings(&settings, source, &declarations)?;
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
            ..SuppressionPolicy::default()
        };
        let remote =
            (environment.remote_files)(settings.remote_file_cache_policy(), &cache_directory);
        let mut project_result = analyze_discovered_project(
            project,
            environment.file_system,
            remote.as_ref(),
            AnalysisSettings {
                rules: &rules,
                declarations: &declarations,
                policy: &policy,
                plugins: &plugins,
                configuration_completeness,
            },
        )?;
        project_result
            .analysis
            .diagnostics
            .extend(configuration_diagnostics);
        checked.push(project_result);
    }
    Ok(checked)
}
