use std::path::Path;
use std::path::PathBuf;

use crate::host::CURRENT_DIRECTORY;
use crate::host::CommittedFileLocation;
use crate::host::FileSystem;
use crate::host::GitRepository;
use crate::host::RemoteFileCachePolicy;
use crate::host::RemoteFileContent;
use crate::host::RemoteRepositoryFiles;
use crate::host::RemoteRetrievalFailure;
use crate::host::RevisionResolution;
use crate::loading::DiscoveredProject;
use crate::loading::DiscoveryError;
use crate::loading::ProjectInput;
use crate::loading::SkippedRepositoryEntry;
use crate::loading::discover_requested_paths;
use crate::loading::project_inputs_in_located_roots;
use crate::loading::resolve_references_in_discovered_project;
use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_linter::declarations::RuleDeclaration;
use actionlint_linter::external::ExternalRuleProviderLoader;
use actionlint_linter::report::CheckReport;
use actionlint_linter::rules::builtin_rule_set;
use actionlint_linter::rules::builtin_rule_set_with_inputs;
use actionlint_linter::suppression::RepositoryRootInSourceNames;
use actionlint_linter::suppression::SuppressionPolicy;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::RemoteRevision;
use actionlint_semantic::RepositoryFileScope;
use actionlint_semantic::cancellation::AnalysisCancellation;
use actionlint_workflow::model::JobKind;

use crate::check::AnalysisSettings;
use crate::check::CheckError;
use crate::check::CheckedProject;
use crate::check::ProjectHosts;
use crate::check::analyze_discovered_project;
use crate::check::load_plugins;
use crate::check_settings::CheckSettings;
use crate::check_settings::EffectiveSettings;
use crate::check_settings::RunnerTarget;
use crate::check_settings::effective_settings;
use crate::check_settings::resolved_lint_settings;
use crate::configuration::ConfigurationProblem;
use crate::configuration::ConfigurationProblemSeverity;
use crate::configuration::configuration_problem_wording;
use crate::plugin_components::ConfiguredPlugin;

pub struct CheckEnvironment<'host> {
    pub file_system: &'host dyn FileSystem,
    pub git: &'host dyn GitRepository,
    pub platform_cache_directory: Option<PathBuf>,
    pub remote_files: &'host dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles>,
    pub external_rule_provider_loader: &'host dyn ExternalRuleProviderLoader,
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
        analysis: CheckReport::new(completeness).with_project_diagnostics(diagnostics),
        plugin_failures: Vec::new(),
        unavailable_plugins: Vec::new(),
        hidden_remote_findings: 0,
        cache_directory: settings.cache_directory.value.clone(),
    }))
}

pub fn project_root_of_the_working_directory(
    file_system: &dyn FileSystem,
) -> Result<PathBuf, CheckError> {
    let inputs =
        project_inputs_in_located_roots(file_system, &[]).map_err(CheckError::of_discovery)?;
    Ok(inputs
        .into_iter()
        .next()
        .map_or_else(|| PathBuf::from(CURRENT_DIRECTORY), |input| input.root))
}

fn selects_runner(project: &Project) -> bool {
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

fn discover_project(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    input: &ProjectInput,
    check_settings: &CheckSettings,
    settings: &EffectiveSettings,
    selects: &dyn Fn(&str) -> bool,
    cancellation: &AnalysisCancellation,
) -> Result<DiscoveredProject, CheckError> {
    let mut project = discover_requested_paths(
        file_system,
        git,
        &input.root,
        &input.requested,
        selects,
        cancellation,
    )
    .map_err(CheckError::of_discovery)?;
    check_settings
        .runner_host_inputs
        .record_on(project.builder_mut(), &input.root)?;
    for source in settings.local_action_sources() {
        project.builder_mut().record_local_action_source(
            source.action_directory.value.clone(),
            source.source_directory.value.clone(),
        );
    }
    Ok(project)
}

struct WithoutRemoteRetrieval;

impl RemoteRepositoryFiles for WithoutRemoteRetrieval {
    fn resolve_revision(
        &self,
        _revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    }

    fn fetch_file(
        &self,
        _location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    }
}

fn holds_document(project: &Project, file: &Path) -> bool {
    project
        .documents()
        .iter()
        .any(|document| Path::new(document.source().name()) == file)
}

pub fn read_project_holding(
    file_system: &dyn FileSystem,
    configuration_files: &dyn FileSystem,
    git: &dyn GitRepository,
    file: &Path,
    other_paths: &[PathBuf],
    check_settings: &CheckSettings,
    cancellation: &AnalysisCancellation,
) -> Result<Option<Project>, CheckError> {
    let located = project_inputs_in_located_roots(file_system, &[file.to_path_buf()])
        .map_err(CheckError::of_discovery)?;
    let paths: Vec<PathBuf> = other_paths
        .iter()
        .filter(|path| {
            file.starts_with(path) || located.iter().any(|input| path.starts_with(&input.root))
        })
        .cloned()
        .chain([file.to_path_buf()])
        .collect();
    let inputs =
        project_inputs_in_located_roots(file_system, &paths).map_err(CheckError::of_discovery)?;
    for input in inputs
        .into_iter()
        .filter(|input| file.starts_with(&input.root))
    {
        let settings = effective_settings(configuration_files, &input.root, check_settings, None)
            .map_err(CheckError::Configuration)?;
        let project = discover_project(
            file_system,
            git,
            &input,
            check_settings,
            &settings,
            &|_| true,
            cancellation,
        )?;
        for entry in project.skipped_entries() {
            if let SkippedRepositoryEntry::UnreadableSymbolicLink { error, .. } = entry {
                return Err(CheckError::Discovery(DiscoveryError::FileSystem(
                    error.clone(),
                )));
            }
        }
        let project = resolve_references_in_discovered_project(
            project,
            file_system,
            &WithoutRemoteRetrieval,
            cancellation,
        )
        .map_err(CheckError::of_resolution)?;
        let project = project.into_builder().build();
        if holds_document(&project, file) {
            return Ok(Some(project));
        }
    }
    Ok(None)
}

pub fn check_paths(
    environment: &CheckEnvironment<'_>,
    paths: &[PathBuf],
    check_settings: &CheckSettings,
    cancellation: &AnalysisCancellation,
) -> Result<Vec<CheckedProject>, CheckError> {
    let mut checked = Vec::new();
    for input in project_inputs_in_located_roots(environment.file_system, paths)
        .map_err(CheckError::of_discovery)?
    {
        let settings = effective_settings(
            environment.file_system,
            &input.root,
            check_settings,
            environment.platform_cache_directory.clone(),
        )
        .map_err(CheckError::Configuration)?;
        let builtin_declarations = builtin_rule_set()
            .map_err(CheckError::InvalidBuiltinRules)?
            .declarations();
        let selection = settings.file_selection();
        let mut project = discover_project(
            environment.file_system,
            environment.git,
            &input,
            check_settings,
            &settings,
            &|path| selection.selects(path),
            cancellation,
        )?;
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
        let cache_directory = settings
            .cache_directory
            .value
            .clone()
            .ok_or(CheckError::NoCacheDirectory)?;
        let plugins = load_plugins(
            &configured_plugins,
            environment.file_system,
            environment.external_rule_provider_loader,
        )?;
        let mut declarations = builtin_declarations;
        declarations.extend(plugins.declarations());
        let source = configuration_source.unwrap_or(SourceId::new(0));
        let lint = resolved_lint_settings(&settings, source, &declarations)?;
        let mut rule_inputs = settings.builtin_rule_inputs(&lint.enablement)?;
        if let Some(service) = &check_settings.runner_host_inputs.service {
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
        if let RunnerTarget::Other(target) = &check_settings.runner_host_inputs.target
            && selects_runner(&project_result.project)
        {
            return Err(CheckError::NoRunnerProviderForTarget {
                target: target.clone(),
            });
        }
        project_result.analysis.diagnostics.extend(
            configuration_diagnostics
                .into_iter()
                .map(actionlint_linter::report::Finding::project),
        );
        project_result.cache_directory = Some(cache_directory);
        checked.push(project_result);
    }
    Ok(checked)
}
