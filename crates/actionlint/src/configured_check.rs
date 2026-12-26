use std::path::Path;
use std::path::PathBuf;

use actionlint_builtin_rules::builtin_rule_set;
use actionlint_builtin_rules::builtin_rule_set_with_inputs;
use actionlint_diagnostic::Completeness;
use actionlint_diagnostic::Diagnostic;
use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::RepositoryFileScope;
use actionlint_project_model::cancellation::AnalysisCancellation;
use actionlint_project_model::host_ports::CURRENT_DIRECTORY;
use actionlint_project_model::host_ports::FileSystem;
use actionlint_project_model::host_ports::GitRepository;
use actionlint_project_model::host_ports::RemoteFileCachePolicy;
use actionlint_project_model::host_ports::RemoteRepositoryFiles;
use actionlint_project_model::loading::DiscoveredProject;
use actionlint_project_model::loading::DiscoveryError;
use actionlint_project_model::loading::discover_requested_paths;
use actionlint_project_model::loading::project_inputs_in_located_roots;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleProviderLoader;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::suppression::RepositoryRootInSourceNames;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_source_text::SourceId;
use actionlint_workflow_documents::model::JobKind;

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
        analysis: AnalysisReport::new(completeness).with_diagnostics(diagnostics),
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

pub fn check_paths_with_configuration(
    environment: &CheckEnvironment<'_>,
    paths: &[PathBuf],
    check_settings: &CheckSettings,
) -> Result<Vec<CheckedProject>, CheckError> {
    check_paths_with_configuration_until_cancelled(
        environment,
        paths,
        check_settings,
        &AnalysisCancellation::never_cancelled(),
    )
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

pub fn check_paths_with_configuration_until_cancelled(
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
        let mut project: DiscoveredProject = discover_requested_paths(
            environment.file_system,
            environment.git,
            &input.root,
            &input.requested,
            &|path| selection.selects(path),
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
