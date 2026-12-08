use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use actionlint_analysis_engine::{AnalysisReport, analyze, sort_diagnostics};

use crate::configured_check::ConfigurationLoadError;
use actionlint_builtin_rules::{builtin_rule_enablement, builtin_rule_set};
use actionlint_diagnostic::{Completeness, InvalidIdentifier, Severity};
use actionlint_host_interfaces::{
    FileSystem, FileSystemEntryKind, GitHubRawFiles, GitRepository, NativeHttpClient,
    RemoteRepositoryFiles, SystemClock, github_token_from_environment,
};
use actionlint_plugin_host::{
    LoadedPlugin, PluginComponent, PluginFailure, PluginHost, PluginHostError, PluginLimits,
    PluginLoadError, run_plugins,
};
use actionlint_plugin_registry::{PluginReference, PluginResolutionError, resolve_plugin};
use actionlint_project_discovery::{
    DiscoveredProject, DiscoveryError, discover_directory, discover_files,
};
use actionlint_project_model::Project;
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy, ResolutionError, resolve_references,
};
use actionlint_report_rendering::ProjectAnalysis;
use actionlint_rule_api::{InvalidRuleDeclaration, RuleDeclaration, RuleSet};
use actionlint_suppression_policy::{
    SuppressionPolicy, UnusedConfiguredIgnoreReporting, apply_policy,
};

#[derive(Debug, Clone, PartialEq)]
pub struct CheckedProject {
    pub project: Project,
    pub analysis: AnalysisReport,
    pub plugin_failures: Vec<PluginFailure>,
}

impl CheckedProject {
    pub fn view(&self) -> ProjectAnalysis<'_> {
        ProjectAnalysis {
            project: &self.project,
            analysis: &self.analysis,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    InvalidBuiltinRules(InvalidRuleDeclaration),
    InvalidPolicyIdentifier(InvalidIdentifier),
    Discovery(DiscoveryError),
    Resolution(ResolutionError),
    PluginRuntime(PluginHostError),
    PluginResolution(PluginResolutionError),
    PluginLoad(PluginLoadError),
    Configuration(ConfigurationLoadError),
    NoCacheDirectory,
}

impl fmt::Display for CheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBuiltinRules(error) => {
                write!(formatter, "the built-in rules are invalid: {error}")
            }
            Self::InvalidPolicyIdentifier(error) => {
                write!(formatter, "the suppression policy is invalid: {error}")
            }
            Self::Discovery(error) => error.fmt(formatter),
            Self::Resolution(error) => error.fmt(formatter),
            Self::PluginRuntime(error) => error.fmt(formatter),
            Self::PluginResolution(error) => error.fmt(formatter),
            Self::PluginLoad(error) => error.fmt(formatter),
            Self::Configuration(error) => error.fmt(formatter),
            Self::NoCacheDirectory => formatter.write_str(
                "the platform has no cache directory; pass --cache-directory or set network.cache-directory",
            ),
        }
    }
}

impl Error for CheckError {}

const CURRENT_DIRECTORY: &str = ".";

pub type GitHubRemoteFiles =
    CachedRemoteRepositoryFiles<GitHubRawFiles<NativeHttpClient>, SystemClock>;

pub fn github_remote_files(
    network_access: NetworkAccess,
    cache_directory: &Path,
    read_environment_variable: impl Fn(&str) -> Option<String>,
) -> GitHubRemoteFiles {
    github_remote_files_with_policy(
        RemoteFileCachePolicy {
            network_access,
            named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
        },
        cache_directory,
        read_environment_variable,
    )
}

pub fn github_remote_files_with_policy(
    policy: RemoteFileCachePolicy,
    cache_directory: &Path,
    read_environment_variable: impl Fn(&str) -> Option<String>,
) -> GitHubRemoteFiles {
    CachedRemoteRepositoryFiles::new(
        GitHubRawFiles::new(
            NativeHttpClient::new(),
            github_token_from_environment(read_environment_variable),
        ),
        SystemClock,
        cache_directory,
        policy,
    )
}

pub struct CheckPlugins {
    host: Option<PluginHost>,
    loaded: Vec<LoadedPlugin>,
}

impl CheckPlugins {
    pub fn none() -> Self {
        Self {
            host: None,
            loaded: Vec::new(),
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.loaded
            .iter()
            .map(|plugin| plugin.name().to_string())
            .collect()
    }

    pub fn declarations(&self) -> Vec<RuleDeclaration> {
        self.loaded
            .iter()
            .flat_map(LoadedPlugin::declarations)
            .collect()
    }
}

pub fn load_plugins(
    references: &[PluginReference],
    cache_directory: &Path,
    limits: PluginLimits,
) -> Result<CheckPlugins, CheckError> {
    if references.is_empty() {
        return Ok(CheckPlugins::none());
    }
    let host = PluginHost::new(cache_directory, limits).map_err(CheckError::PluginRuntime)?;
    let mut loaded: Vec<LoadedPlugin> = Vec::with_capacity(references.len());
    for reference in references {
        let resolved = resolve_plugin(reference).map_err(CheckError::PluginResolution)?;
        let display_name = resolved.reference.to_string();
        let plugin = host
            .load(PluginComponent {
                display_name: &display_name,
                bytes: &resolved.component_bytes,
            })
            .map_err(CheckError::PluginLoad)?;
        if loaded.iter().any(|earlier| earlier.name() == plugin.name()) {
            return Err(CheckError::PluginLoad(
                PluginLoadError::DuplicatePluginName {
                    plugin: plugin.name().clone(),
                },
            ));
        }
        loaded.push(plugin);
    }
    Ok(CheckPlugins {
        host: Some(host),
        loaded,
    })
}

pub fn check_paths(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    remote: &dyn RemoteRepositoryFiles,
    paths: &[PathBuf],
) -> Result<Vec<CheckedProject>, CheckError> {
    check_paths_with_plugins(file_system, git, remote, paths, &CheckPlugins::none())
}

pub fn check_paths_with_plugins(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    remote: &dyn RemoteRepositoryFiles,
    paths: &[PathBuf],
    plugins: &CheckPlugins,
) -> Result<Vec<CheckedProject>, CheckError> {
    let rules = builtin_rule_set().map_err(CheckError::InvalidBuiltinRules)?;
    let mut declarations = rules.declarations();
    declarations.extend(plugins.declarations());
    let policy = SuppressionPolicy {
        enablement: builtin_rule_enablement().map_err(CheckError::InvalidPolicyIdentifier)?,
        ..SuppressionPolicy::default()
    };
    let current_directory = [PathBuf::from(CURRENT_DIRECTORY)];
    let paths = if paths.is_empty() {
        &current_directory[..]
    } else {
        paths
    };
    let mut discovered = Vec::new();
    let mut files = Vec::new();
    for path in paths {
        let kind = file_system
            .entry_kind(path)
            .map_err(|error| CheckError::Discovery(DiscoveryError::FileSystem(error)))?;
        if kind == Some(FileSystemEntryKind::Directory) {
            discovered
                .push(discover_directory(file_system, git, path).map_err(CheckError::Discovery)?);
        } else {
            files.push(path.clone());
        }
    }
    if !files.is_empty() {
        discovered.push(
            discover_files(file_system, git, Path::new(CURRENT_DIRECTORY), &files)
                .map_err(CheckError::Discovery)?,
        );
    }
    discovered
        .into_iter()
        .map(|project| {
            analyze_discovered_project(
                project,
                file_system,
                remote,
                AnalysisSettings {
                    rules: &rules,
                    declarations: &declarations,
                    policy: &policy,
                    plugins,
                    configuration_completeness: Completeness::complete(),
                },
            )
        })
        .collect()
}

pub(crate) struct AnalysisSettings<'settings> {
    pub(crate) rules: &'settings RuleSet,
    pub(crate) declarations: &'settings [RuleDeclaration],
    pub(crate) policy: &'settings SuppressionPolicy,
    pub(crate) plugins: &'settings CheckPlugins,
    pub(crate) configuration_completeness: Completeness,
}

pub(crate) fn analyze_discovered_project(
    project: DiscoveredProject,
    file_system: &dyn FileSystem,
    remote: &dyn RemoteRepositoryFiles,
    settings: AnalysisSettings<'_>,
) -> Result<CheckedProject, CheckError> {
    let AnalysisSettings {
        rules,
        declarations,
        policy,
        plugins,
        configuration_completeness,
    } = settings;
    let project =
        resolve_references(project, file_system, remote).map_err(CheckError::Resolution)?;
    let mut analysis = analyze(&project, rules);
    let mut plugin_failures = Vec::new();
    if let Some(host) = &plugins.host {
        let plugin_run = run_plugins(host, &plugins.loaded, &project);
        analysis.diagnostics.extend(plugin_run.diagnostics);
        sort_diagnostics(&mut analysis.diagnostics);
        analysis.completeness = plugin_run
            .failures
            .iter()
            .map(|failure| Completeness::incomplete(failure.to_string()))
            .fold(
                std::mem::take(&mut analysis.completeness),
                Completeness::combined_with,
            );
        plugin_failures = plugin_run.failures;
    }
    analysis.completeness =
        std::mem::take(&mut analysis.completeness).combined_with(configuration_completeness);
    let policy = SuppressionPolicy {
        unused_configured_ignores: if analysis.completeness.is_complete() {
            UnusedConfiguredIgnoreReporting::ReportUnusedConfiguredIgnores
        } else {
            UnusedConfiguredIgnoreReporting::WithholdBecauseTheAnalysisIsIncomplete
        },
        ..policy.clone()
    };
    let outcome = apply_policy(
        &project,
        declarations,
        std::mem::take(&mut analysis.diagnostics),
        &policy,
    )
    .map_err(CheckError::InvalidPolicyIdentifier)?;
    analysis.diagnostics = outcome.diagnostics;
    Ok(CheckedProject {
        project,
        analysis,
        plugin_failures,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckVerdict {
    NoErrorDiagnostics,
    ErrorDiagnostics,
    RuleDefects,
    PluginFailures,
}

pub fn check_verdict(projects: &[CheckedProject]) -> CheckVerdict {
    let analyses = || projects.iter().map(|checked| &checked.analysis);
    if analyses().any(|analysis| !analysis.rule_defects.is_empty()) {
        CheckVerdict::RuleDefects
    } else if projects
        .iter()
        .any(|checked| !checked.plugin_failures.is_empty())
    {
        CheckVerdict::PluginFailures
    } else if analyses()
        .flat_map(|analysis| &analysis.diagnostics)
        .any(|diagnostic| diagnostic.severity() == Severity::Error)
    {
        CheckVerdict::ErrorDiagnostics
    } else {
        CheckVerdict::NoErrorDiagnostics
    }
}
