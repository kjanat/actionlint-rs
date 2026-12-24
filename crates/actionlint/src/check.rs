use std::error::Error;
use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, OnceLock};

use actionlint_analysis_cancellation::{AnalysisCancellation, AnalysisCancelled};
#[cfg(not(target_arch = "wasm32"))]
use actionlint_analysis_engine::sort_diagnostics;
use actionlint_analysis_engine::{AnalysisReport, analyze_until_cancelled};

use crate::configuration_messages::{
    runner_snapshot_problem_help, runner_snapshot_problem_statement,
};
use crate::configured_check::{ConfigurationLoadError, project_inputs_in_located_roots};
use actionlint_builtin_rules::builtin_rule_set;
#[cfg(all(test, not(target_arch = "wasm32")))]
use actionlint_configuration::NO_PLUGIN_OPTIONS;
use actionlint_configuration::RunnerSnapshotProblem;
use actionlint_diagnostic::{Completeness, Diagnostic, InvalidIdentifier};
#[cfg(not(target_arch = "wasm32"))]
use actionlint_diagnostic::{IncompleteRuleAnalysis, Location, RuleId, Severity, UnevaluatedPlace};
use actionlint_host_interfaces::{FileSystem, GitRepository, RemoteRepositoryFiles};
#[cfg(not(target_arch = "wasm32"))]
use actionlint_host_interfaces::{
    GitHubRawFiles, NativeHttpClient, SystemClock, github_token_from_environment,
};
#[cfg(not(target_arch = "wasm32"))]
pub use actionlint_plugin_host::{CompiledComponentStorage, PluginFailure, PluginLimits};
#[cfg(not(target_arch = "wasm32"))]
use actionlint_plugin_host::{
    LoadedPlugin, PluginComponent, PluginHost, PluginHostError, PluginLoadError, PluginRuleSubject,
    UncheckedScript, run_plugins,
};
#[cfg(not(target_arch = "wasm32"))]
use actionlint_plugin_registry::resolve_plugin;
use actionlint_plugin_registry::{PluginReference, PluginResolutionError};
use actionlint_project_discovery::{
    DiscoveredProject, DiscoveryError, SkippedRepositoryEntry, discover_requested_paths,
    inspect_action_execution_files, location_name, read_workflow_name_inventory,
};
use actionlint_project_model::{DocumentOrigin, Project, RepositoryFileScope};
#[cfg(not(target_arch = "wasm32"))]
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy, default_cache_directory,
};
use actionlint_reference_resolution::{ResolutionError, resolve_references_in_discovered_project};
use actionlint_report_rendering::ProjectAnalysis;
use actionlint_rule_api::{InvalidRuleDeclaration, RuleDeclaration, RuleSet};
use actionlint_shell_command_analysis::CustomShells;
#[cfg(not(target_arch = "wasm32"))]
use actionlint_suppression_policy::RuleState;
use actionlint_suppression_policy::{
    RemoteFindingVisibility, RuleEnablement, SuppressionPolicy, UnusedConfiguredIgnoreReporting,
    apply_policy_counting_findings_withheld_from_the_report,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredPlugin {
    pub reference: PluginReference,
    pub options: String,
}

impl ConfiguredPlugin {
    pub fn component(path: PathBuf, options: String) -> Self {
        Self {
            reference: PluginReference::LocalComponentFile { path },
            options,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckedProject {
    pub project: Project,
    pub analysis: AnalysisReport,
    pub plugin_failures: Vec<PluginFailure>,
    pub unavailable_plugins: Vec<PluginReference>,
    pub hidden_remote_findings: usize,
    pub cache_directory: Option<PathBuf>,
}

#[derive(Clone)]
pub enum PluginSupport {
    #[cfg(not(target_arch = "wasm32"))]
    RunComponents(PluginRuntime),
    ReportConfiguredPluginsAsUnavailable,
}

#[cfg(not(target_arch = "wasm32"))]
const COMPILED_PLUGIN_COMPONENT_DIRECTORY: &str = "compiled-plugin-components";

#[cfg(not(target_arch = "wasm32"))]
fn compiled_component_storage(user_cache_directory: Option<PathBuf>) -> CompiledComponentStorage {
    match user_cache_directory {
        Some(directory) => CompiledComponentStorage::ProcessMemoryAndUserCacheDirectory {
            directory: directory.join(COMPILED_PLUGIN_COMPONENT_DIRECTORY),
        },
        None => CompiledComponentStorage::ProcessMemory,
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct PluginRuntime {
    shared: Arc<PluginRuntimeState>,
}

#[cfg(not(target_arch = "wasm32"))]
struct PluginRuntimeState {
    limits: PluginLimits,
    storage: CompiledComponentStorage,
    host: OnceLock<Result<Arc<PluginHost>, PluginHostError>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PluginRuntime {
    pub fn new(limits: PluginLimits, storage: CompiledComponentStorage) -> Self {
        Self {
            shared: Arc::new(PluginRuntimeState {
                limits,
                storage,
                host: OnceLock::new(),
            }),
        }
    }

    pub fn in_user_cache_directory(limits: PluginLimits) -> Self {
        Self::new(
            limits,
            compiled_component_storage(default_cache_directory()),
        )
    }

    pub fn compilation_count(&self) -> usize {
        self.shared
            .host
            .get()
            .and_then(|host| host.as_ref().ok())
            .map_or(0, |host| host.compilation_count())
    }

    fn host(&self) -> Result<Arc<PluginHost>, CheckError> {
        let state = &*self.shared;
        state
            .host
            .get_or_init(|| PluginHost::new(state.limits, state.storage.clone()).map(Arc::new))
            .clone()
            .map_err(CheckError::PluginRuntime)
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginFailure {}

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
    #[cfg(not(target_arch = "wasm32"))]
    PluginRuntime(PluginHostError),
    PluginResolution(PluginResolutionError),
    #[cfg(not(target_arch = "wasm32"))]
    PluginLoad(PluginLoadError),
    Configuration(ConfigurationLoadError),
    RunnerSnapshot(RunnerSnapshotProblem),
    NoRunnerProviderForTarget {
        target: String,
    },
    NoCacheDirectory,
    Cancelled(AnalysisCancelled),
}

impl CheckError {
    pub(crate) fn of_discovery(error: DiscoveryError) -> Self {
        match error {
            DiscoveryError::Cancelled(cancelled) => Self::Cancelled(cancelled),
            other @ DiscoveryError::PathNotFound(_)
            | other @ DiscoveryError::ExpectedDirectory(_)
            | other @ DiscoveryError::ExpectedFile(_)
            | other @ DiscoveryError::PathIsNotUtf8(_)
            | other @ DiscoveryError::FileSystem(_)
            | other @ DiscoveryError::Git(_)
            | other @ DiscoveryError::Project { .. } => Self::Discovery(other),
        }
    }

    fn of_resolution(error: ResolutionError) -> Self {
        match error {
            ResolutionError::Cancelled(cancelled) => Self::Cancelled(cancelled),
            other @ ResolutionError::Project { .. } => Self::Resolution(other),
        }
    }

    pub fn help(&self) -> Option<&'static str> {
        match self {
            Self::NoCacheDirectory => Some("pass --cache-directory or set network.cache-directory"),
            Self::RunnerSnapshot(problem) => Some(runner_snapshot_problem_help(problem)),
            Self::NoRunnerProviderForTarget { .. } => Some("pass --runner-target github"),
            Self::InvalidBuiltinRules(_)
            | Self::InvalidPolicyIdentifier(_)
            | Self::Discovery(_)
            | Self::Resolution(_)
            | Self::PluginResolution(_)
            | Self::Configuration(_)
            | Self::Cancelled(_) => None,
            #[cfg(not(target_arch = "wasm32"))]
            Self::PluginRuntime(_) | Self::PluginLoad(_) => None,
        }
    }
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
            #[cfg(not(target_arch = "wasm32"))]
            Self::PluginRuntime(error) => error.fmt(formatter),
            Self::PluginResolution(error) => error.fmt(formatter),
            #[cfg(not(target_arch = "wasm32"))]
            Self::PluginLoad(error) => error.fmt(formatter),
            Self::Configuration(error) => error.fmt(formatter),
            Self::RunnerSnapshot(problem) => {
                formatter.write_str(&runner_snapshot_problem_statement(problem))
            }
            Self::NoRunnerProviderForTarget { target } => write!(
                formatter,
                "no runner provider serves the runner target \"{target}\" of the runs-on in this project"
            ),
            Self::NoCacheDirectory => formatter.write_str("the platform has no cache directory"),
            Self::Cancelled(cancelled) => cancelled.fmt(formatter),
        }
    }
}

impl Error for CheckError {}

#[cfg(not(target_arch = "wasm32"))]
pub type GitHubRemoteFiles =
    CachedRemoteRepositoryFiles<GitHubRawFiles<NativeHttpClient>, SystemClock>;

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
pub struct CheckPlugins {
    host: Option<Arc<PluginHost>>,
    loaded: Vec<LoadedPlugin>,
    unavailable: Vec<PluginReference>,
}

#[cfg(target_arch = "wasm32")]
pub struct CheckPlugins {
    unavailable: Vec<PluginReference>,
}

#[cfg(target_arch = "wasm32")]
impl CheckPlugins {
    pub fn none() -> Self {
        Self {
            unavailable: Vec::new(),
        }
    }

    pub fn names(&self) -> Vec<String> {
        Vec::new()
    }

    pub fn declarations(&self) -> Vec<RuleDeclaration> {
        Vec::new()
    }

    pub fn unavailable(references: &[PluginReference]) -> Self {
        Self {
            unavailable: references.to_vec(),
        }
    }

    pub fn unavailable_references(&self) -> &[PluginReference] {
        &self.unavailable
    }
}

#[cfg(target_arch = "wasm32")]
struct NotesHiddenByAnError;

#[cfg(target_arch = "wasm32")]
impl NotesHiddenByAnError {
    fn added_where_no_error_stands(
        self,
        completeness: Completeness,
        _diagnostics: &[Diagnostic],
    ) -> Completeness {
        completeness
    }
}

#[cfg(target_arch = "wasm32")]
fn run_check_plugins(
    _plugins: &CheckPlugins,
    _project: &Project,
    _analysis: &mut AnalysisReport,
    _shells: &CustomShells,
    _enablement: &RuleEnablement,
) -> (Vec<PluginFailure>, NotesHiddenByAnError) {
    (Vec::new(), NotesHiddenByAnError)
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct NotesHiddenByAnError {
    unchecked_scripts: Vec<UncheckedScript>,
    script_rules: Vec<RuleId>,
    skipped_rules: Vec<UnevaluatedPlace>,
}

#[cfg(not(target_arch = "wasm32"))]
impl NotesHiddenByAnError {
    fn added_where_no_error_stands(
        self,
        completeness: Completeness,
        diagnostics: &[Diagnostic],
    ) -> Completeness {
        let errors = || {
            diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.severity() == Severity::Error)
        };
        let completeness = self
            .unchecked_scripts
            .into_iter()
            .filter(|script| !errors().any(|error| error.origin() == script.location))
            .fold(completeness, |completeness, script| {
                completeness.combined_with(Completeness::incomplete_for_rules_at(
                    script.reason.to_string(),
                    &self.script_rules,
                    script.location,
                ))
            });
        self.skipped_rules
            .into_iter()
            .filter(|note| !errors().any(|error| shows_an_error_of_its_plugin_there(note, error)))
            .fold(completeness, Completeness::with_unevaluated_place)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn shows_an_error_of_its_plugin_there(note: &UnevaluatedPlace, error: &Diagnostic) -> bool {
    plugin_name_of_rule(error.rule()) == plugin_name_of_rule(&note.rule)
        && error.origin().source == note.location.source
        && note.location.span.contains_span(error.origin().span)
}

#[cfg(not(target_arch = "wasm32"))]
fn is_shown_as_an_error(diagnostic: &Diagnostic, enablement: &RuleEnablement) -> bool {
    match enablement.state_of_code(diagnostic.rule(), diagnostic.code()) {
        RuleState::Enabled => diagnostic.severity() == Severity::Error,
        RuleState::EnabledWithSeverity(severity) => severity == Severity::Error,
        RuleState::Disabled => false,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn plugin_name_of_rule(rule: &RuleId) -> &str {
    rule.namespace().unwrap_or(rule.as_str())
}

#[cfg(not(target_arch = "wasm32"))]
fn run_check_plugins(
    plugins: &CheckPlugins,
    project: &Project,
    analysis: &mut AnalysisReport,
    shells: &CustomShells,
    enablement: &RuleEnablement,
) -> (Vec<PluginFailure>, NotesHiddenByAnError) {
    let Some(host) = &plugins.host else {
        return (Vec::new(), NotesHiddenByAnError::default());
    };
    let plugin_run = run_plugins(host, &plugins.loaded, project, shells);
    let errors_of_plugin_rules: Vec<Diagnostic> = plugin_run
        .diagnostics
        .iter()
        .filter(|diagnostic| is_shown_as_an_error(diagnostic, enablement))
        .cloned()
        .collect();
    analysis.diagnostics.extend(plugin_run.diagnostics);
    sort_diagnostics(&mut analysis.diagnostics);
    let script_rules: Vec<_> = plugins
        .loaded
        .iter()
        .flat_map(LoadedPlugin::rules)
        .filter(|rule| matches!(rule.subject, PluginRuleSubject::RunScript { .. }))
        .map(|rule| rule.declaration.id())
        .collect();
    let script_rule_analyses: Vec<IncompleteRuleAnalysis> = plugin_run
        .unchecked_scripts
        .iter()
        .filter(|script| script.reason.leaves_the_script_language_unknown())
        .flat_map(|script| {
            script_rules.iter().map(|rule| IncompleteRuleAnalysis {
                rule: (*rule).clone(),
                unchecked_location: script.step_location,
            })
        })
        .collect();
    let diagnostics = &analysis.diagnostics;
    let mut hidden = NotesHiddenByAnError::default();
    let script_rule_ids: Vec<RuleId> = script_rules.iter().map(|rule| (*rule).clone()).collect();
    hidden.script_rules.clone_from(&script_rule_ids);
    let mut unchecked_scripts = Vec::new();
    let mut noted_shells: Vec<(String, Location)> = Vec::new();
    for script in plugin_run.unchecked_scripts {
        let noted = (script.reason.to_string(), script.location);
        if noted_shells.contains(&noted) {
            continue;
        }
        noted_shells.push(noted);
        let an_error_stands_there = diagnostics.iter().any(|diagnostic| {
            is_shown_as_an_error(diagnostic, enablement) && diagnostic.origin() == script.location
        });
        if an_error_stands_there {
            hidden.unchecked_scripts.push(script);
        } else {
            unchecked_scripts.push(Completeness::incomplete_for_rules_at(
                script.reason.to_string(),
                &script_rule_ids,
                script.location,
            ));
        }
    }
    let completeness = plugin_run
        .failures
        .iter()
        .map(|failure| Completeness::incomplete(failure.to_string()))
        .chain(unchecked_scripts)
        .fold(
            std::mem::take(&mut analysis.completeness),
            Completeness::combined_with,
        );
    let completeness = script_rule_analyses
        .into_iter()
        .fold(completeness, Completeness::with_incomplete_rule_analysis);
    analysis.completeness =
        plugin_run
            .unevaluated_places
            .into_iter()
            .fold(completeness, |completeness, note| {
                let completeness =
                    completeness.with_incomplete_rule_analysis(IncompleteRuleAnalysis {
                        rule: note.rule.clone(),
                        unchecked_location: note.location,
                    });
                if errors_of_plugin_rules
                    .iter()
                    .any(|error| shows_an_error_of_its_plugin_there(&note, error))
                {
                    hidden.skipped_rules.push(note);
                    completeness
                } else {
                    completeness.with_unevaluated_place(note)
                }
            });
    (plugin_run.failures, hidden)
}

#[cfg(not(target_arch = "wasm32"))]
impl CheckPlugins {
    pub fn none() -> Self {
        Self::unavailable(&[])
    }

    pub fn unavailable(references: &[PluginReference]) -> Self {
        Self {
            host: None,
            loaded: Vec::new(),
            unavailable: references.to_vec(),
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

    pub fn unavailable_references(&self) -> &[PluginReference] {
        &self.unavailable
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_plugins(
    configured: &[ConfiguredPlugin],
    runtime: &PluginRuntime,
) -> Result<CheckPlugins, CheckError> {
    if configured.is_empty() {
        return Ok(CheckPlugins::none());
    }
    let host = runtime.host()?;
    let builtin_rules = builtin_rule_set()
        .map_err(CheckError::InvalidBuiltinRules)?
        .declarations();
    let mut loaded: Vec<LoadedPlugin> = Vec::with_capacity(configured.len());
    for plugin in configured {
        let resolved = resolve_plugin(&plugin.reference).map_err(CheckError::PluginResolution)?;
        let display_name = resolved.reference.to_string();
        let loaded_plugin = host
            .load(PluginComponent {
                display_name: &display_name,
                bytes: &resolved.component_bytes,
            })
            .map_err(CheckError::PluginLoad)?
            .with_options(plugin.options.clone());
        if loaded
            .iter()
            .any(|earlier| earlier.name() == loaded_plugin.name())
        {
            return Err(CheckError::PluginLoad(
                PluginLoadError::DuplicatePluginName {
                    plugin: loaded_plugin.name().clone(),
                },
            ));
        }
        if let Some(rule) = loaded_plugin.rules().iter().find(|rule| {
            builtin_rules
                .iter()
                .any(|builtin| builtin.id() == rule.declaration.id())
        }) {
            return Err(CheckError::PluginLoad(PluginLoadError::BuiltinRuleId {
                plugin: loaded_plugin.name().clone(),
                rule: rule.declaration.id().clone(),
            }));
        }
        loaded.push(loaded_plugin);
    }
    Ok(CheckPlugins {
        host: Some(host),
        loaded,
        unavailable: Vec::new(),
    })
}

pub fn builtin_rule_enablement() -> Result<RuleEnablement, InvalidRuleDeclaration> {
    Ok(RuleEnablement::defaults_declared_by(
        &builtin_rule_set()?.declarations(),
    ))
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
        enablement: RuleEnablement::defaults_declared_by(&declarations),
        ..SuppressionPolicy::default()
    };
    let cancellation = AnalysisCancellation::never_cancelled();
    let mut discovered = Vec::new();
    for input in project_inputs_in_located_roots(file_system, paths)? {
        discovered.push(
            discover_requested_paths(
                file_system,
                git,
                &input.root,
                &input.requested,
                &|_| true,
                &cancellation,
            )
            .map_err(CheckError::of_discovery)?,
        );
    }
    discovered
        .into_iter()
        .map(|project| {
            analyze_discovered_project(
                project,
                ProjectHosts {
                    file_system,
                    git,
                    remote,
                    repository_file_scope: RepositoryFileScope::WholeRepository,
                },
                AnalysisSettings {
                    rules: &rules,
                    declarations: &declarations,
                    policy: &policy,
                    plugins,
                    custom_shells: &CustomShells::default(),
                    configuration_completeness: Completeness::complete(),
                },
                &cancellation,
            )
        })
        .collect()
}

pub(crate) struct AnalysisSettings<'settings> {
    pub(crate) rules: &'settings RuleSet,
    pub(crate) declarations: &'settings [RuleDeclaration],
    pub(crate) policy: &'settings SuppressionPolicy,
    pub(crate) plugins: &'settings CheckPlugins,
    pub(crate) custom_shells: &'settings CustomShells,
    pub(crate) configuration_completeness: Completeness,
}

pub(crate) struct ProjectHosts<'host> {
    pub(crate) file_system: &'host dyn FileSystem,
    pub(crate) git: &'host dyn GitRepository,
    pub(crate) remote: &'host dyn RemoteRepositoryFiles,
    pub(crate) repository_file_scope: RepositoryFileScope,
}

pub(crate) fn analyze_discovered_project(
    project: DiscoveredProject,
    hosts: ProjectHosts<'_>,
    settings: AnalysisSettings<'_>,
    cancellation: &AnalysisCancellation,
) -> Result<CheckedProject, CheckError> {
    let AnalysisSettings {
        rules,
        declarations,
        policy,
        plugins,
        custom_shells,
        configuration_completeness,
    } = settings;
    let mut project = project;
    let skipped_entries: Vec<Completeness> = project
        .skipped_entries()
        .iter()
        .map(|entry| {
            Completeness::incomplete(match entry {
                SkippedRepositoryEntry::NeitherFileNorDirectory { repository_path } => format!(
                    "\"{}\" is neither a regular file nor a directory, and the check skipped it",
                    location_name(project.root(), repository_path)
                ),
                SkippedRepositoryEntry::UnreadableSymbolicLink {
                    repository_path,
                    error,
                } => format!(
                    "\"{}\" is a symbolic link that the check cannot read, and the check skipped it: {error}",
                    location_name(project.root(), repository_path)
                ),
            })
        })
        .collect();
    project
        .builder_mut()
        .record_repository_file_scope(hosts.repository_file_scope);
    let mut project = resolve_references_in_discovered_project(
        project,
        hosts.file_system,
        hosts.remote,
        cancellation,
    )
    .map_err(CheckError::of_resolution)?;
    inspect_action_execution_files(&mut project, hosts.file_system, hosts.git);
    read_workflow_name_inventory(&mut project, hosts.file_system).map_err(|error| {
        CheckError::Discovery(DiscoveryError::Project {
            path: project.file_location(".github/workflows"),
            error,
        })
    })?;
    let project = project.into_builder().build();
    let mut analysis =
        analyze_until_cancelled(&project, rules, cancellation).map_err(CheckError::Cancelled)?;
    let (plugin_failures, notes_hidden_by_an_error) = run_check_plugins(
        plugins,
        &project,
        &mut analysis,
        custom_shells,
        &policy.enablement,
    );
    let unavailable_plugins = plugins.unavailable_references().to_vec();
    let plugin_rules_skip_remote_documents = policy.remote_findings
        == RemoteFindingVisibility::EveryFinding
        && !plugins.names().is_empty()
        && project
            .documents()
            .iter()
            .any(|document| document.origin() == DocumentOrigin::RemoteRepositoryFile);
    if plugin_rules_skip_remote_documents {
        analysis.completeness = std::mem::take(&mut analysis.completeness).combined_with(
            Completeness::incomplete(
                "plugin rules run on the project files only, and report nothing in remote actions and reusable workflows",
            ),
        );
    }
    analysis.completeness = skipped_entries.into_iter().fold(
        policy
            .enablement
            .completeness_of_enabled_rules(std::mem::take(&mut analysis.completeness))
            .combined_with(configuration_completeness),
        Completeness::combined_with,
    );
    let policy = SuppressionPolicy {
        unused_configured_ignores: if analysis.completeness.is_complete()
            && unavailable_plugins.is_empty()
        {
            UnusedConfiguredIgnoreReporting::ReportUnusedConfiguredIgnores
        } else {
            UnusedConfiguredIgnoreReporting::WithholdBecauseTheAnalysisIsIncomplete
        },
        ..policy.clone()
    };
    let outcome = apply_policy_counting_findings_withheld_from_the_report(
        &project,
        declarations,
        std::mem::take(&mut analysis.diagnostics),
        std::mem::take(&mut analysis.findings_withheld_until_the_called_workflow_is_checked),
        &analysis.completeness,
        &policy,
    )
    .map_err(CheckError::InvalidPolicyIdentifier)?;
    analysis.diagnostics = outcome.diagnostics;
    analysis.completeness = policy.enablement.completeness_of_enabled_rules(
        notes_hidden_by_an_error.added_where_no_error_stands(
            std::mem::take(&mut analysis.completeness),
            &analysis.diagnostics,
        ),
    );
    Ok(CheckedProject {
        project,
        analysis,
        plugin_failures,
        unavailable_plugins,
        hidden_remote_findings: outcome.hidden_remote_findings,
        cache_directory: None,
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
        .any(Diagnostic::fails_the_check)
    {
        CheckVerdict::ErrorDiagnostics
    } else {
        CheckVerdict::NoErrorDiagnostics
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn compiled_components_go_below_the_user_cache_directory_when_the_platform_has_one() {
        similar_asserts::assert_eq!(
            actual: compiled_component_storage(Some(PathBuf::from("/home/user/.cache/actionlint"))),
            expected: CompiledComponentStorage::ProcessMemoryAndUserCacheDirectory {
                directory: PathBuf::from("/home/user/.cache/actionlint/compiled-plugin-components"),
            }
        );
        similar_asserts::assert_eq!(
            actual: compiled_component_storage(None),
            expected: CompiledComponentStorage::ProcessMemory
        );
    }

    #[test]
    fn a_runtime_starts_its_host_for_the_first_plugin() {
        let runtime = PluginRuntime::new(
            PluginLimits::default(),
            CompiledComponentStorage::ProcessMemory,
        );
        let plugins = load_plugins(&[], &runtime).unwrap_or_else(|error| panic!("{error}"));
        similar_asserts::assert_eq!(actual: plugins.names(), expected: Vec::<String>::new());
        assert!(runtime.shared.host.get().is_none());
        similar_asserts::assert_eq!(actual: runtime.compilation_count(), expected: 0);
        let missing = ConfiguredPlugin::component(
            PathBuf::from("missing-plugin.wasm"),
            NO_PLUGIN_OPTIONS.to_owned(),
        );
        assert!(matches!(
            load_plugins(&[missing], &runtime),
            Err(CheckError::PluginResolution(_))
        ));
        assert!(matches!(runtime.shared.host.get(), Some(Ok(_))));
        similar_asserts::assert_eq!(actual: runtime.compilation_count(), expected: 0);
    }
}
