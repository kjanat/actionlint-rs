use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use actionlint_project_model::cancellation::AnalysisCancellation;
use actionlint_project_model::cancellation::AnalysisCancelled;

use crate::check_settings::ConfigurationLoadError;
use crate::configuration::RunnerSnapshotProblem;
use crate::configuration::runner_snapshot_problem_statement;
use crate::places_of_errors::PlacesOfErrors;
use crate::plugin_components::ConfiguredPlugin;
use crate::plugin_components::PluginReference;
use crate::plugin_components::PluginResolutionError;
use crate::plugin_components::resolve_plugin;
use crate::report_rendering::ProjectAnalysis;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_builtin_rules::go_rule_names::GO_RULE_NAMES;
use actionlint_diagnostic::Completeness;
use actionlint_diagnostic::Diagnostic;
use actionlint_diagnostic::DistinctValues;
use actionlint_diagnostic::IncompleteRuleAnalysis;
use actionlint_diagnostic::InvalidIdentifier;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::UnevaluatedPlace;
use actionlint_project_model::DocumentOrigin;
use actionlint_project_model::Project;
use actionlint_project_model::RepositoryFileScope;
use actionlint_project_model::host_ports::FileSystem;
use actionlint_project_model::host_ports::GitRepository;
use actionlint_project_model::host_ports::RemoteRepositoryFiles;
use actionlint_project_model::host_ports::location_name;
use actionlint_project_model::loading::DiscoveredProject;
use actionlint_project_model::loading::DiscoveryError;
use actionlint_project_model::loading::ResolutionError;
use actionlint_project_model::loading::SkippedRepositoryEntry;
use actionlint_project_model::loading::discover_requested_paths;
use actionlint_project_model::loading::inspect_action_execution_files;
use actionlint_project_model::loading::project_inputs_in_located_roots;
use actionlint_project_model::loading::read_workflow_name_inventory;
use actionlint_project_model::loading::resolve_references_in_discovered_project;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::external_rule_providers::ConfiguredPluginComponent;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleProvider;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleProviderLoader;
use actionlint_rule_analysis::external_rule_providers::PluginFailure;
use actionlint_rule_analysis::external_rule_providers::PluginLoadError;
use actionlint_rule_analysis::external_rule_providers::PluginSupport;
use actionlint_rule_analysis::external_rule_providers::UncheckedScript;
use actionlint_rule_analysis::external_rule_providers::run_external_rule_providers;
use actionlint_rule_analysis::finding_completion::RemoteFindingVisibility;
use actionlint_rule_analysis::project_analysis::analyze_until_cancelled;
use actionlint_rule_analysis::project_analysis::sort_diagnostics;
use actionlint_rule_analysis::rule_declarations::InvalidRuleDeclaration;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_enablement::RuleEnablement;
use actionlint_rule_analysis::rule_enablement::RuleState;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_rule_analysis::suppression::UnusedConfiguredIgnoreReporting;
use actionlint_rule_analysis::suppression::apply_policy_counting_findings_withheld_from_the_report;

#[derive(Debug, Clone, PartialEq)]
pub struct CheckedProject {
    pub project: Project,
    pub analysis: AnalysisReport,
    pub plugin_failures: Vec<PluginFailure>,
    pub unavailable_plugins: Vec<PluginReference>,
    pub hidden_remote_findings: usize,
    pub cache_directory: Option<PathBuf>,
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
    PluginResolution(PluginResolutionError),
    PluginLoad(PluginLoadError),
    Configuration(ConfigurationLoadError),
    RunnerSnapshot(RunnerSnapshotProblem),
    NoRunnerProviderForTarget { target: String },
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
            Self::PluginResolution(error) => error.fmt(formatter),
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

pub struct CheckPlugins {
    providers: Vec<Box<dyn ExternalRuleProvider>>,
    unavailable: Vec<PluginReference>,
}

#[derive(Default)]
struct NotesHiddenByAnError {
    unchecked_scripts: Vec<UncheckedScript>,
    script_rules: Vec<RuleId>,
    skipped_rules: Vec<UnevaluatedPlace>,
}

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
        let places_of_errors = PlacesOfErrors::new(errors().map(Diagnostic::origin));
        let errors_by_plugin = places_of_errors_by_plugin(errors());
        let completeness = self
            .unchecked_scripts
            .into_iter()
            .filter(|script| !places_of_errors.has_one_at_the_shell_of(script))
            .fold(completeness, |completeness, script| {
                completeness.combined_with(Completeness::incomplete_for_rules_at(
                    script.reason.to_string(),
                    &self.script_rules,
                    script.location,
                ))
            });
        self.skipped_rules
            .into_iter()
            .filter(|note| !shows_an_error_of_its_plugin_there(note, &errors_by_plugin))
            .fold(completeness, Completeness::with_unevaluated_place)
    }
}

fn places_of_errors_by_plugin<'diagnostic>(
    errors: impl Iterator<Item = &'diagnostic Diagnostic>,
) -> HashMap<String, PlacesOfErrors> {
    let mut origins_by_plugin: HashMap<&str, Vec<Location>> = HashMap::new();
    for error in errors {
        origins_by_plugin
            .entry(plugin_name_of_rule(error.rule()))
            .or_default()
            .push(error.origin());
    }
    origins_by_plugin
        .into_iter()
        .map(|(plugin, origins)| (plugin.to_owned(), PlacesOfErrors::new(origins)))
        .collect()
}

fn shows_an_error_of_its_plugin_there(
    note: &UnevaluatedPlace,
    errors_by_plugin: &HashMap<String, PlacesOfErrors>,
) -> bool {
    errors_by_plugin
        .get(plugin_name_of_rule(&note.rule))
        .is_some_and(|errors| errors.has_one_within(note.location))
}

fn is_shown_as_an_error(diagnostic: &Diagnostic, enablement: &RuleEnablement) -> bool {
    match enablement.state_of_code(diagnostic.rule(), diagnostic.code()) {
        RuleState::Enabled => diagnostic.severity() == Severity::Error,
        RuleState::EnabledWithSeverity(severity) => severity == Severity::Error,
        RuleState::Disabled => false,
    }
}

fn plugin_name_of_rule(rule: &RuleId) -> &str {
    rule.namespace().unwrap_or(rule.as_str())
}

fn run_check_plugins(
    plugins: &CheckPlugins,
    project: &Project,
    analysis: &mut AnalysisReport,
    shells: &CustomShells,
    enablement: &RuleEnablement,
) -> (Vec<PluginFailure>, NotesHiddenByAnError) {
    if plugins.providers.is_empty() {
        return (Vec::new(), NotesHiddenByAnError::default());
    }
    let plugin_run = run_external_rule_providers(&plugins.providers, project, shells);
    let shown_errors_by_plugin = places_of_errors_by_plugin(
        plugin_run
            .diagnostics
            .iter()
            .filter(|diagnostic| is_shown_as_an_error(diagnostic, enablement)),
    );
    analysis.diagnostics.extend(plugin_run.diagnostics);
    sort_diagnostics(&mut analysis.diagnostics);
    let script_rule_ids: Vec<RuleId> = plugins
        .providers
        .iter()
        .flat_map(|provider| provider.run_script_rule_ids())
        .collect();
    let script_rule_analyses: Vec<IncompleteRuleAnalysis> = plugin_run
        .unchecked_scripts
        .iter()
        .filter(|script| script.reason.leaves_the_script_language_unknown())
        .flat_map(|script| {
            script_rule_ids.iter().map(|rule| IncompleteRuleAnalysis {
                rule: rule.clone(),
                unchecked_location: script.step_location,
            })
        })
        .collect();
    let places_of_shown_errors = PlacesOfErrors::new(
        analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| is_shown_as_an_error(diagnostic, enablement))
            .map(Diagnostic::origin),
    );
    let mut hidden = NotesHiddenByAnError::default();
    hidden.script_rules.clone_from(&script_rule_ids);
    let mut unchecked_scripts = Vec::new();
    let mut noted_shells: DistinctValues<(String, Location)> = DistinctValues::default();
    for script in plugin_run.unchecked_scripts {
        if !noted_shells.add((script.reason.to_string(), script.location)) {
            continue;
        }
        if places_of_shown_errors.has_one_at_the_shell_of(&script) {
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
                if shows_an_error_of_its_plugin_there(&note, &shown_errors_by_plugin) {
                    hidden.skipped_rules.push(note);
                    completeness
                } else {
                    completeness.with_unevaluated_place(note)
                }
            });
    (plugin_run.failures, hidden)
}

impl CheckPlugins {
    pub fn none() -> Self {
        Self::unavailable(&[])
    }

    fn unavailable(references: &[PluginReference]) -> Self {
        Self {
            providers: Vec::new(),
            unavailable: references.to_vec(),
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.providers
            .iter()
            .map(|provider| provider.name().to_string())
            .collect()
    }

    pub fn declarations(&self) -> Vec<RuleDeclaration> {
        self.providers
            .iter()
            .flat_map(|provider| provider.declarations())
            .collect()
    }

    pub fn unavailable_references(&self) -> &[PluginReference] {
        &self.unavailable
    }
}

pub fn load_plugins(
    configured: &[ConfiguredPlugin],
    file_system: &dyn FileSystem,
    loader: &dyn ExternalRuleProviderLoader,
) -> Result<CheckPlugins, CheckError> {
    if configured.is_empty() {
        return Ok(CheckPlugins::none());
    }
    let load_component = match loader.start().map_err(CheckError::PluginLoad)? {
        PluginSupport::LoadsComponents(load_component) => load_component,
        PluginSupport::ReportsEachPluginAsUnavailable => {
            let references: Vec<PluginReference> = configured
                .iter()
                .map(|plugin| plugin.reference.clone())
                .collect();
            return Ok(CheckPlugins::unavailable(&references));
        }
    };
    let builtin_rules = builtin_rule_set()
        .map_err(CheckError::InvalidBuiltinRules)?
        .declarations();
    let mut providers: Vec<Box<dyn ExternalRuleProvider>> = Vec::with_capacity(configured.len());
    for plugin in configured {
        let resolved =
            resolve_plugin(file_system, &plugin.reference).map_err(CheckError::PluginResolution)?;
        let provider = load_component(ConfiguredPluginComponent {
            display_name: &resolved.reference.to_string(),
            bytes: &resolved.component_bytes,
            options: &plugin.options,
        })
        .map_err(CheckError::PluginLoad)?;
        if providers
            .iter()
            .any(|earlier| earlier.name() == provider.name())
        {
            return Err(CheckError::PluginLoad(
                PluginLoadError::DuplicatePluginName {
                    plugin: provider.name().clone(),
                },
            ));
        }
        if let Some(rule) = provider.declarations().iter().find(|rule| {
            builtin_rules
                .iter()
                .any(|builtin| builtin.id() == rule.id())
        }) {
            return Err(CheckError::PluginLoad(PluginLoadError::BuiltinRuleId {
                plugin: provider.name().clone(),
                rule: rule.id().clone(),
            }));
        }
        providers.push(provider);
    }
    Ok(CheckPlugins {
        providers,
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
    for input in
        project_inputs_in_located_roots(file_system, paths).map_err(CheckError::of_discovery)?
    {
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
        GO_RULE_NAMES,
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use crate::configuration::NO_PLUGIN_OPTIONS;
    use actionlint_project_model::hosts_without_effects::InMemoryFileSystem;

    use super::*;

    #[derive(Default)]
    struct LoaderThatCountsItsStarts {
        starts: Cell<usize>,
    }

    impl ExternalRuleProviderLoader for LoaderThatCountsItsStarts {
        fn start(&self) -> Result<PluginSupport<'_>, PluginLoadError> {
            self.starts.set(self.starts.get() + 1);
            Ok(PluginSupport::LoadsComponents(Box::new(|component| {
                Err(PluginLoadError::Compilation {
                    component: component.display_name.to_owned(),
                    detail: "this loader compiles nothing".to_owned(),
                })
            })))
        }
    }

    #[test]
    fn a_runtime_starts_its_host_for_the_first_plugin() {
        let loader = LoaderThatCountsItsStarts::default();
        let file_system = InMemoryFileSystem::new();
        let plugins =
            load_plugins(&[], &file_system, &loader).unwrap_or_else(|error| panic!("{error}"));
        similar_asserts::assert_eq!(actual: plugins.names(), expected: Vec::<String>::new());
        similar_asserts::assert_eq!(actual: loader.starts.get(), expected: 0);
        let missing = ConfiguredPlugin::component(
            PathBuf::from("missing-plugin.wasm"),
            NO_PLUGIN_OPTIONS.to_owned(),
        );
        assert!(matches!(
            load_plugins(&[missing], &file_system, &loader),
            Err(CheckError::PluginResolution(_))
        ));
        similar_asserts::assert_eq!(actual: loader.starts.get(), expected: 1);
    }
}
