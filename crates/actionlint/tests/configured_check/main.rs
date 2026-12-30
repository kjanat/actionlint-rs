use actionlint_semantic::RepositoryFileScope;
use indoc::formatdoc;
use indoc::indoc;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use actionlint::CachedDocument;
use actionlint::CheckEnvironment;
use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::CheckedProject;
use actionlint::ConfigurationChoice;
use actionlint::ConfigurationLoadError;
use actionlint::ConfiguredPlugin;
use actionlint::DownloadedDocumentCache;
use actionlint::DownloadedDocumentCacheFailure;
use actionlint::EnforcedLifecyclePolicyProblem;
use actionlint::PolicyNetworkAccess;
use actionlint::RunnerHostInputs;
use actionlint::RunnerProviderChoice;
use actionlint::RunnerTarget;
use actionlint::SettingOrigin;
use actionlint::SettingValue;
use actionlint::acquire_enforced_lifecycle_policies;
use actionlint::builtin_rule_enablement;
use actionlint::check_configuration_file;
use actionlint::check_paths;
use actionlint::configuration::ConfigurationProblemKind;
use actionlint::configuration::ResolvedLintSettings;
use actionlint::configuration::RunnerSnapshotProblem;
use actionlint::configuration::SettingPath;
use actionlint::configuration::parse_runner_snapshot;
use actionlint::effective_settings;
use actionlint::host::HttpClient;
use actionlint::host::HttpFailure;
use actionlint::host::HttpGetRequest;
use actionlint::host::HttpResponse;
use actionlint::host::HttpResponseBody;
use actionlint::host::NamedReferenceFreshness;
use actionlint::host::NetworkAccess;
use actionlint::host::RemoteFileCachePolicy;
use actionlint::host::RemoteRepositoryFiles;
use actionlint::load_configuration;
use actionlint::memory::InMemoryFileSystem;
use actionlint::memory::InMemoryRemoteRepositoryFiles;
use actionlint::memory::NoGitRepository;
use actionlint::resolved_lint_settings;
use actionlint_diagnostics::IncompletenessNote;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_github::runners::CalendarDate;
use actionlint_github::runners::LifecycleEventKind;
use actionlint_github::runners::LifecycleNotification;
use actionlint_github::runners::LifecyclePolicy;
use actionlint_github::runners::LifecycleRuleLevel;
use actionlint_github::runners::LifecycleSubject;
use actionlint_github::runners::NotificationSeverity;
use actionlint_github::runners::NotificationStart;
use actionlint_github::runners::ServerVersion;
use actionlint_github::runners::WorkflowService;
use actionlint_linter::completion::RemoteFindingVisibility;
use actionlint_linter::enablement::RuleEnablement;
use actionlint_linter::enablement::RuleState;
use actionlint_linter::external::LoaderThatReportsEachPluginAsUnavailable;
use actionlint_linter::external::UncheckedScriptReason;
use actionlint_linter::rules::BuiltinRuleInputs;
use actionlint_linter::rules::JobTimeoutLimits;
use actionlint_linter::rules::MacOsJobsPerMatrixLimit;
use actionlint_linter::rules::PermissionRequirement;
use actionlint_linter::rules::RepositoryNames;
use actionlint_linter::rules::RepositoryRunnerLabels;
use actionlint_linter::rules::TimeoutMinutes;
use actionlint_linter::rules::builtin_rule_set;
use actionlint_linter::suppression::SuppressionPermission;
use actionlint_plugin::CompiledComponentStorage;
use actionlint_plugin::PluginLimits;
use actionlint_plugin::WasmtimeRuleProviderLoader;
use actionlint_semantic::RemoteFileLocation;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;
use actionlint_semantic::RunnerProvider;
use actionlint_semantic::cancellation::AnalysisCancellation;
use actionlint_semantic::cancellation::AnalysisCancellationRequester;
use actionlint_semantic::cancellation::AnalysisCancelled;
use actionlint_semantic::shells::CustomShell;
use actionlint_semantic::shells::CustomShells;
use actionlint_semantic::shells::ScriptLanguage;
use actionlint_semantic::shells::UnknownScriptLanguageReason;
use actionlint_test_plugins::host_protocol_probe_plugin_component;
use actionlint_test_plugins::rshellcheck_plugin_component;
use actionlint_test_plugins::step_name_required_plugin_component;
use actionlint_workflow::glob::parse_runner_label_pattern;

mod call_cycle;
mod checkout_fix;
#[path = "../shared_support/located_text.rs"]
mod located_text;
mod manifest_findings;
mod rejected_call_path;

use located_text::rules_and_located_texts_of_each_incompleteness_note;
use located_text::text_before_on_the_line_and_text_under_the_span;

const WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo "::set-output name=a::b"
          - run: echo ${{ join('x', ',') }}
          - run: ""
"#};

const SKIPPED_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo
            shell: fish
"#};

const CONFIGURATION: &str = indoc! {r#"
    lint:
      rules:
        correctness:
          deprecated-commands: warn
          join-literal: on
        disable: [cron-schedule]
    mystery: 1
    files:
      excludes: [".github/workflows/skipped.yml"]
    ignores:
      - rule: empty-run
        file: .github/workflows/ci.yml
      - rule: job-id
        job: never
"#};

fn repository(configuration: &str) -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", WORKFLOW)
        .with_file("repo/.github/workflows/skipped.yml", SKIPPED_WORKFLOW)
        .with_file("repo/.github/actionlint.yaml", configuration)
}

fn no_remote_files(
    _policy: RemoteFileCachePolicy,
    _directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(InMemoryRemoteRepositoryFiles::new())
}

fn environment<'host>(
    file_system: &'host InMemoryFileSystem,
    remote_files: &'host dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles>,
    platform_cache_directory: Option<PathBuf>,
) -> CheckEnvironment<'host> {
    CheckEnvironment {
        file_system,
        git: &NoGitRepository,
        platform_cache_directory,
        remote_files,
        external_rule_provider_loader: &LoaderThatReportsEachPluginAsUnavailable,
        repository_file_scope: RepositoryFileScope::WholeRepository,
    }
}

/// The files with the component of each plugin that the check settings name.
fn with_plugin_components(
    file_system: &InMemoryFileSystem,
    check_settings: &CheckSettings,
) -> InMemoryFileSystem {
    check_settings
        .plugin_components
        .iter()
        .fold(file_system.clone(), |file_system, component| {
            file_system.with_file_of_bytes(component, std::fs::read(component).unwrap())
        })
}

fn plugins_compiled_in_memory() -> WasmtimeRuleProviderLoader {
    WasmtimeRuleProviderLoader::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemory,
    )
}

fn check(
    file_system: &InMemoryFileSystem,
    check_settings: &CheckSettings,
) -> Result<Vec<CheckedProject>, CheckError> {
    check_paths(
        &CheckEnvironment {
            external_rule_provider_loader: &plugins_compiled_in_memory(),
            ..environment(
                &with_plugin_components(file_system, check_settings),
                &no_remote_files,
                Some(PathBuf::from("platform-cache")),
            )
        },
        &[PathBuf::from("repo")],
        check_settings,
        &AnalysisCancellation::never_cancelled(),
    )
}

type Finding = (String, String, String, Severity);

fn findings(checked: &[CheckedProject]) -> Vec<Finding> {
    checked
        .iter()
        .flat_map(|checked| {
            checked.analysis.diagnostics.iter().map(|diagnostic| {
                (
                    checked
                        .project
                        .source(diagnostic.origin().source)
                        .map(|source| source.name().to_owned())
                        .unwrap_or_default(),
                    diagnostic.rule().to_string(),
                    diagnostic.code().to_string(),
                    diagnostic.severity(),
                )
            })
        })
        .collect()
}

fn finding(file: &str, rule: &str, code: &str, severity: Severity) -> Finding {
    (file.to_owned(), rule.to_owned(), code.to_owned(), severity)
}

const CI: &str = "repo/.github/workflows/ci.yml";
const CONFIGURATION_FILE: &str = "repo/.github/actionlint.yaml";

type ConfigurationFinding<'checked> = (&'checked str, Severity, &'checked str, &'checked str);

fn configuration_findings(checked: &CheckedProject) -> Vec<ConfigurationFinding<'_>> {
    checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "configuration")
        .map(|diagnostic| {
            let (text_before_on_the_line, text_under_the_span) =
                text_before_on_the_line_and_text_under_the_span(
                    &checked.project,
                    diagnostic.origin(),
                );
            (
                diagnostic.code().as_str(),
                diagnostic.severity(),
                text_before_on_the_line,
                text_under_the_span,
            )
        })
        .collect()
}

#[test]
fn the_project_configuration_sets_levels_selects_files_and_ignores_findings() {
    let checked = check(&repository(CONFIGURATION), &CheckSettings::default()).unwrap();
    similar_asserts::assert_eq!(
        actual: checked[0]
            .project
            .documents()
            .iter()
            .map(|document| document.source().name())
            .collect::<Vec<_>>(),
        expected: [CI],
    );
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [
            finding(
                CI,
                "deprecated-commands",
                "deprecated-workflow-command",
                Severity::Warning
            ),
            finding(
                CI,
                "join-literal",
                "join-of-string-literal",
                Severity::Information
            ),
            finding(
                CONFIGURATION_FILE,
                "unused-suppression",
                "unused-configured-ignore",
                Severity::Information
            ),
            finding(
                CONFIGURATION_FILE,
                "configuration",
                "unknown-configuration-key",
                Severity::Warning
            ),
        ],
    );
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [],
    );
}

#[test]
fn unsupported_settings_make_the_analysis_incomplete_and_withhold_unused_ignores() {
    let configuration = formatdoc!(
        r#"
        {CONFIGURATION}extends:
          - base.yml
    "#
    );
    let checked = check(&repository(&configuration), &CheckSettings::default()).unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked)
            .into_iter()
            .filter(|(_, rule, _, _)| rule == "unused-suppression")
            .collect::<Vec<_>>(),
        expected: [],
    );
    similar_asserts::assert_eq!(
        actual: checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        expected: [
            "setting \"extends\" belongs to the Go configuration format and has no implementation here, so the check ignores it"
        ],
    );
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [(vec![], None, vec![("", "extends")])],
    );
}

#[test]
fn invalid_configuration_values_are_error_diagnostics_in_the_configuration_file() {
    let checked = check(
        &repository(indoc! {r#"
            lint:
              rules:
                preset: most
        "#}),
        &CheckSettings::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: configuration_findings(&checked[0]),
        expected: [(
            "invalid-configuration-value",
            Severity::Error,
            "preset: ",
            "most"
        )],
    );
}

#[test]
fn no_configuration_and_an_explicit_configuration_file_replace_discovery() {
    let file_system = repository(CONFIGURATION).with_file(
        "other.toml",
        indoc! {r#"
            [lint.rules]
            preset = "none"
        "#},
    );
    let checked = check(
        &file_system,
        &CheckSettings {
            configuration: ConfigurationChoice::NoConfiguration,
            ..CheckSettings::default()
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: checked[0].project.documents().len(), expected: 2);
    assert!(findings(&checked).contains(&finding(
        CI,
        "deprecated-commands",
        "deprecated-workflow-command",
        Severity::Error
    )));
    let checked = check(
        &file_system,
        &CheckSettings {
            configuration: ConfigurationChoice::UseFile(PathBuf::from("other.toml")),
            ..CheckSettings::default()
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: findings(&checked), expected: []);
}

#[test]
fn configuration_files_that_cannot_be_loaded_stop_the_check() {
    let directory = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", WORKFLOW)
        .with_file("repo/.github/actionlint.yaml/inside", "");
    assert!(matches!(
        check(&directory, &CheckSettings::default()),
        Err(CheckError::Configuration(ConfigurationLoadError::NotAFile(path))) if path == Path::new("repo/.github/actionlint.yaml")
    ));
    let unknown_format = CheckSettings {
        configuration: ConfigurationChoice::UseFile(PathBuf::from("settings.ini")),
        ..CheckSettings::default()
    };
    assert!(matches!(
        check(&repository(CONFIGURATION), &unknown_format),
        Err(CheckError::Configuration(
            ConfigurationLoadError::UnknownFormat(_)
        ))
    ));
    let missing = CheckSettings {
        configuration: ConfigurationChoice::UseFile(PathBuf::from("missing.toml")),
        ..CheckSettings::default()
    };
    let error = check(&repository(CONFIGURATION), &missing).unwrap_err();
    assert!(matches!(
        error,
        CheckError::Configuration(ConfigurationLoadError::Unreadable(_))
    ));
    assert!(
        error
            .to_string()
            .starts_with("the configuration file cannot be read: missing.toml: ")
    );
    similar_asserts::assert_eq!(
        actual: ConfigurationLoadError::NotAFile(PathBuf::from("a")).to_string(),
        expected: "a: the configuration file is not a regular file"
    );
    similar_asserts::assert_eq!(
        actual: ConfigurationLoadError::UnknownFormat(PathBuf::from("a.ini")).to_string(),
        expected: "a.ini: the configuration file name ends in none of .yaml, .yml, .json, .jsonc and .toml"
    );
}

const NETWORK: &str = indoc! {r#"
    network:
      offline: true
      cache-directory: .cache/actionlint
      refetch-named-references-after: 2h
    lint:
      remote-findings: all
    plugins:
      - name: example
        component: plugins/example.wasm
"#};

#[test]
fn flags_override_the_configuration_file_and_the_file_overrides_the_defaults() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/actionlint.yaml", NETWORK);
    let root = Path::new("repo");
    let from_file = effective_settings(
        &file_system,
        root,
        &CheckSettings::default(),
        Some(PathBuf::from("platform-cache")),
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: from_file.network_access.value, expected: NetworkAccess::Offline);
    assert!(matches!(
        from_file.network_access.origin,
        SettingOrigin::ConfigurationFile { .. }
    ));
    similar_asserts::assert_eq!(
        actual: from_file.cache_directory.value,
        expected: Some(PathBuf::from("repo/.cache/actionlint"))
    );
    similar_asserts::assert_eq!(
        actual: from_file.named_reference_freshness.value,
        expected: Duration::from_secs(7200)
    );
    similar_asserts::assert_eq!(
        actual: from_file.remote_file_cache_policy(),
        expected: RemoteFileCachePolicy {
            network_access: NetworkAccess::Offline,
            named_reference_freshness: NamedReferenceFreshness::RefetchAfter(Duration::from_secs(
                7200
            )),
        }
    );
    similar_asserts::assert_eq!(
        actual: from_file
            .plugin_components
            .iter()
            .map(|plugin| plugin.value.clone())
            .collect::<Vec<_>>(),
        expected: [ConfiguredPlugin::component(
            PathBuf::from("repo/plugins/example.wasm"),
            "{}".to_owned()
        )]
    );
    similar_asserts::assert_eq!(
        actual: from_file.remote_findings.value,
        expected: RemoteFindingVisibility::EveryFinding
    );
    let loaded = from_file.configuration.as_ref().unwrap();
    let text_at_the_origin = |origin: SettingOrigin| match origin {
        SettingOrigin::ConfigurationFile { span } => loaded.source.slice(span),
        SettingOrigin::BuiltInDefault | SettingOrigin::CheckSettings => None,
    };
    similar_asserts::assert_eq!(
        actual: [
            text_at_the_origin(from_file.remote_findings.origin),
            text_at_the_origin(from_file.network_access.origin),
        ],
        expected: [Some("all"), Some("true")],
    );
    let from_flags = effective_settings(
        &file_system,
        root,
        &CheckSettings {
            configuration: ConfigurationChoice::DiscoverInProjectRoot,
            network_access: Some(NetworkAccess::Online),
            cache_directory: Some(PathBuf::from("flag-cache")),
            plugin_components: vec![PathBuf::from("flag.wasm")],
            remote_findings: Some(RemoteFindingVisibility::OnlyFindingsThatFailTheRun),
            ..CheckSettings::default()
        },
        Some(PathBuf::from("platform-cache")),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: from_flags.remote_findings,
        expected: SettingValue {
            value: RemoteFindingVisibility::OnlyFindingsThatFailTheRun,
            origin: SettingOrigin::CheckSettings,
        }
    );
    similar_asserts::assert_eq!(actual: from_flags.network_access.value, expected: NetworkAccess::Online);
    similar_asserts::assert_eq!(actual: from_flags.network_access.origin, expected: SettingOrigin::CheckSettings);
    similar_asserts::assert_eq!(
        actual: from_flags.cache_directory.value,
        expected: Some(PathBuf::from("flag-cache"))
    );
    similar_asserts::assert_eq!(
        actual: from_flags
            .plugin_components
            .iter()
            .map(|plugin| (
                plugin.value.clone(),
                plugin.origin == SettingOrigin::CheckSettings
            ))
            .collect::<Vec<_>>(),
        expected: [
            (
                ConfiguredPlugin::component(
                    PathBuf::from("repo/plugins/example.wasm"),
                    "{}".to_owned()
                ),
                false
            ),
            (
                ConfiguredPlugin::component(PathBuf::from("flag.wasm"), "{}".to_owned()),
                true
            )
        ]
    );
    let defaults = effective_settings(
        &InMemoryFileSystem::new().with_file("repo/.git/HEAD", ""),
        root,
        &CheckSettings::default(),
        Some(PathBuf::from("platform-cache")),
    )
    .unwrap();
    assert!(defaults.configuration.is_none());
    similar_asserts::assert_eq!(
        actual: defaults.remote_findings,
        expected: SettingValue {
            value: RemoteFindingVisibility::OnlyFindingsThatFailTheRun,
            origin: SettingOrigin::BuiltInDefault,
        }
    );
    similar_asserts::assert_eq!(actual: defaults.network_access.value, expected: NetworkAccess::Online);
    similar_asserts::assert_eq!(
        actual: defaults.network_access.origin,
        expected: SettingOrigin::BuiltInDefault
    );
    similar_asserts::assert_eq!(
        actual: defaults.cache_directory.value,
        expected: Some(PathBuf::from("platform-cache"))
    );
    similar_asserts::assert_eq!(
        actual: defaults.named_reference_freshness.value,
        expected: Duration::from_secs(86_400)
    );
    assert!(defaults.file_selection().selects_every_file());
    let online_file = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/actionlint.yaml",
            indoc! {r#"
                network:
                  offline: false
            "#},
        );
    let online = effective_settings(&online_file, root, &CheckSettings::default(), None).unwrap();
    similar_asserts::assert_eq!(actual: online.network_access.value, expected: NetworkAccess::Online);
    similar_asserts::assert_eq!(actual: online.cache_directory.value, expected: None);
}

#[test]
fn the_check_builds_remote_files_with_the_effective_policy_and_cache_directory() {
    let calls: RefCell<Vec<(RemoteFileCachePolicy, PathBuf)>> = RefCell::new(Vec::new());
    let recording =
        |policy: RemoteFileCachePolicy, directory: &Path| -> Box<dyn RemoteRepositoryFiles> {
            calls.borrow_mut().push((policy, directory.to_path_buf()));
            Box::new(InMemoryRemoteRepositoryFiles::new())
        };
    let file_system = repository(indoc! {r#"
        network:
          offline: true
    "#});
    check_paths(
        &environment(
            &file_system,
            &recording,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from("repo")],
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap();
    check_paths(
        &environment(
            &file_system,
            &recording,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from("repo")],
        &CheckSettings {
            network_access: Some(NetworkAccess::Online),
            cache_directory: Some(PathBuf::from("flag-cache")),
            ..CheckSettings::default()
        },
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap();
    let calls = calls.into_inner();
    similar_asserts::assert_eq!(
        actual: calls
            .iter()
            .map(|(policy, directory)| (policy.network_access, directory.clone()))
            .collect::<Vec<_>>(),
        expected: [
            (NetworkAccess::Offline, PathBuf::from("platform-cache")),
            (NetworkAccess::Online, PathBuf::from("flag-cache")),
        ]
    );
    let no_cache = check_paths(
        &environment(&file_system, &no_remote_files, None),
        &[PathBuf::from("repo")],
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
    );
    assert!(matches!(no_cache, Err(CheckError::NoCacheDirectory)));
    similar_asserts::assert_eq!(
        actual: CheckError::NoCacheDirectory.to_string(),
        expected: "the platform has no cache directory"
    );
}

#[test]
fn named_files_are_checked_with_the_configuration_of_the_current_directory_even_when_excluded() {
    let file_system = InMemoryFileSystem::new()
        .with_file(".git/HEAD", "")
        .with_file(
            ".github/actionlint.yaml",
            indoc! {r#"
            files:
              excludes: ["**"]
            lint:
              rules:
                correctness:
                  shell-name: warn
        "#},
        )
        .with_file("skipped.yml", SKIPPED_WORKFLOW);
    let checked = check_paths(
        &environment(&file_system, &no_remote_files, Some(PathBuf::from("cache"))),
        &[PathBuf::from("skipped.yml")],
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [finding(
            "skipped.yml",
            "shell-name",
            "unknown-shell-name",
            Severity::Warning
        )]
    );
}

#[test]
fn the_configuration_file_gives_the_builtin_rules_the_repository_settings_the_rule_options_and_the_shells()
 {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/actionlint.yaml",
            indoc! {r#"
                repository:
                  runners: ['gpu-*']
                  variables: { DEPLOY_REGION: null, STAGE: production }
                  secrets: [DEPLOY_KEY]
                  service: { kind: ghes, version: '3.14' }
                shells:
                  - command: actions-shell rust-script {0}
                    language: rust
                lint:
                  lifecycle:
                    policies:
                      - id: notify-early
                        description: Notify before support ends.
                        match: { subjects: [language-runtimes], events: [support-ends] }
                        notifications: [{ starts: { before: 30d }, severity: warning }]
                  rules:
                    conventions:
                      job-timeout:
                        level: on
                        options: { min-minutes: 5, max-minutes: 60 }
                      excessive-macos-runner-usage:
                        level: on
                        options: { max-macos-jobs-per-matrix: 8 }
                    security:
                      missing-permissions:
                        level: error
                        options: { require-at: workflow }
            "#},
        );
    let settings = effective_settings(
        &file_system,
        Path::new("repo"),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: settings.builtin_rule_inputs(&RuleEnablement::default()).unwrap(),
        expected: BuiltinRuleInputs {
            repository_runner_labels: RepositoryRunnerLabels::Declared(vec![
                parse_runner_label_pattern("gpu-*").unwrap()
            ]),
            repository_variables: RepositoryNames::Declared(vec![
                "DEPLOY_REGION".to_owned(),
                "STAGE".to_owned()
            ]),
            repository_secrets: RepositoryNames::Declared(vec!["DEPLOY_KEY".to_owned()]),
            job_timeout_limits: JobTimeoutLimits::new(
                TimeoutMinutes::new(5.0),
                TimeoutMinutes::new(60.0)
            )
            .unwrap(),
            permission_requirement: PermissionRequirement::Workflow,
            mac_os_jobs_per_matrix_limit: MacOsJobsPerMatrixLimit::new(8).unwrap(),
            repository_service: WorkflowService::GitHubEnterpriseServer {
                version: ServerVersion::parse("3.14"),
            },
            lifecycle_policies: vec![LifecyclePolicy::new(
                "notify-early",
                "Notify before support ends.",
                "repo/.github/actionlint.yaml",
                vec![LifecycleSubject::LanguageRuntimes],
                vec![LifecycleEventKind::SupportEnds],
                vec![LifecycleNotification {
                    start: NotificationStart::DaysBeforeTheEffectiveDate(30),
                    severity: NotificationSeverity::Warning,
                }],
            )],
            enforced_lifecycle_policies: Vec::new(),
            runner_support_level: LifecycleRuleLevel::Default,
            runtime_lifecycle_level: LifecycleRuleLevel::Default,
            custom_shells: CustomShells::new(vec![CustomShell::new(
                "actions-shell rust-script {0}",
                ScriptLanguage::new("rust").unwrap()
            )]),
        },
    );
    let without_configuration = effective_settings(
        &InMemoryFileSystem::new().with_file("repo/.git/HEAD", ""),
        Path::new("repo"),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: without_configuration.builtin_rule_inputs(&RuleEnablement::default()).unwrap(),
        expected: BuiltinRuleInputs::default(),
    );
}

#[test]
fn the_rule_inputs_carry_the_configured_level_of_each_lifecycle_rule() {
    let settings = effective_settings(
        &InMemoryFileSystem::new().with_file("repo/.git/HEAD", ""),
        Path::new("repo"),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    let levels_under = |runner_support, runtime_lifecycle| {
        let enablement = RuleEnablement::default()
            .with_state(RuleId::new("runner-support").unwrap(), runner_support)
            .with_state(RuleId::new("runtime-lifecycle").unwrap(), runtime_lifecycle);
        let inputs = settings.builtin_rule_inputs(&enablement).unwrap();
        (inputs.runner_support_level, inputs.runtime_lifecycle_level)
    };
    similar_asserts::assert_eq!(
        actual: [
            levels_under(RuleState::Enabled, RuleState::Disabled),
            levels_under(
                RuleState::EnabledWithSeverity(Severity::Error),
                RuleState::EnabledWithSeverity(Severity::Information)
            ),
        ],
        expected: [
            (LifecycleRuleLevel::Default, LifecycleRuleLevel::Off),
            (
                LifecycleRuleLevel::Fixed(NotificationSeverity::Error),
                LifecycleRuleLevel::Fixed(NotificationSeverity::Information)
            ),
        ],
    );
}

#[test]
fn invalid_repository_settings_are_configuration_errors() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: gpu-1
                    steps:
                      - run: ./build.sh
            "#},
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            indoc! {r#"
                repository:
                  runners: ['gpu-[', 'gpu-?']
                  mystery: 1
                  secrets: [TOKEN]
            "#},
        );
    let checked = check(&file_system, &CheckSettings::default()).unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [
            finding(
                CONFIGURATION_FILE,
                "configuration",
                "invalid-configuration-value",
                Severity::Error
            ),
            finding(
                CONFIGURATION_FILE,
                "configuration",
                "unknown-configuration-key",
                Severity::Error
            ),
        ],
    );
    similar_asserts::assert_eq!(
        actual: configuration_findings(&checked[0]),
        expected: [
            (
                "invalid-configuration-value",
                Severity::Error,
                "runners: [",
                "'gpu-['"
            ),
            (
                "unknown-configuration-key",
                Severity::Error,
                "",
                "mystery"
            ),
        ],
    );
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [(
            vec!["executable-bit"],
            Some("repo/.github/workflows/ci.yml"),
            vec![("- run: ", "./build.sh")]
        )],
    );
}

const MAPPED_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v6
          - uses: ./unmapped-missing
          - uses: ./mapped-missing
          - uses: ./generated
            with:
              undeclared: value
"#};

/// The mapping form follows the local action source mappings of the Go implementation.
///
/// - [`config.md`, lines 559 to 566][local-actions]
///
/// [local-actions]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L559-L566
#[test]
fn local_actions_map_generated_action_directories_to_their_source() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", MAPPED_WORKFLOW)
        .with_file(
            "repo/actions/source/action.yml",
            indoc! {r#"
                name: source
                description: d
                runs:
                  using: composite
                  steps:
                    - run: echo
                      shell: bash
            "#},
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            indoc! {r#"
                local-actions:
                  ./generated/: $/actions/./source
                  ./mapped-missing: ./nowhere
            "#},
        );
    let checkout = RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: "actions".to_owned(),
                name: "checkout".to_owned(),
            },
            git_ref: "v6".to_owned(),
        },
        path: "action.yml".to_owned(),
    };
    let checked = check_paths(
        &environment(
            &file_system,
            &|_, _| {
                Box::new(InMemoryRemoteRepositoryFiles::new().with_file(
                    &checkout,
                    indoc! {r#"
                        name: Checkout
                        description: Check out a repository
                        runs:
                          using: node24
                          main: dist/index.js
                    "#},
                ))
            },
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from("repo")],
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap();
    let ci_findings: Vec<Finding> = findings(&checked)
        .into_iter()
        .filter(|(file, _, _, _)| file == CI)
        .collect();
    similar_asserts::assert_eq!(
        actual: ci_findings,
        expected: [
            finding(
                CI,
                "missing-local-action",
                "local-action-not-found",
                Severity::Error
            ),
            finding(
                CI,
                "missing-local-action",
                "local-action-not-found",
                Severity::Error
            ),
            finding(
                CI,
                "unknown-input",
                "input-not-declared-by-action",
                Severity::Warning
            ),
        ],
    );
    similar_asserts::assert_eq!(
        actual: checked[0].project.local_action_source("generated"),
        expected: Some("actions/source"),
    );
}

#[test]
fn invalid_local_action_directories_are_configuration_errors() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", WORKFLOW)
        .with_file(
            "repo/.github/actionlint.yaml",
            indoc! {r#"
                local-actions:
                  generated: ./source
                  ./up: ./a/../../b
                  ./x: './${{ inputs.dir }}'
                  ./same: ./a
                  $/same: ./b
                  ./number: 1
            "#},
        );
    let checked = check(&file_system, &CheckSettings::default()).unwrap();
    similar_asserts::assert_eq!(
        actual: configuration_findings(&checked[0]),
        expected: [
            (
                "invalid-configuration-value",
                Severity::Error,
                "",
                "generated"
            ),
            (
                "invalid-configuration-value",
                Severity::Error,
                "./up: ",
                "./a/../../b"
            ),
            (
                "invalid-configuration-value",
                Severity::Error,
                "./x: ",
                "'./${{ inputs.dir }}'"
            ),
            (
                "invalid-configuration-value",
                Severity::Error,
                "",
                "$/same"
            ),
            (
                "invalid-configuration-value",
                Severity::Error,
                "./number: ",
                "1"
            ),
        ],
    );
}

#[test]
fn the_configuration_file_comes_from_the_project_root_of_the_start_directory() {
    let configuration_name = |file_system: &InMemoryFileSystem, start: &str| {
        load_configuration(
            file_system,
            Path::new(start),
            &ConfigurationChoice::DiscoverInProjectRoot,
        )
        .unwrap()
        .map(|loaded| loaded.source.name().to_owned())
    };
    let nested = InMemoryFileSystem::new()
        .with_file("outer/.git/HEAD", "")
        .with_file("outer/.github/actionlint.yaml", "{}\n")
        .with_file("outer/inner/.git", "gitdir: ../.git/worktrees/inner\n")
        .with_file("outer/inner/.github/actionlint.toml", "")
        .with_file("outer/inner/deep/.github/actionlint.yaml", "{}\n")
        .with_file("outer/plain/.github/actionlint.yaml", "{}\n");
    similar_asserts::assert_eq!(
        actual: configuration_name(&nested, "outer/inner/src"),
        expected: Some("outer/inner/.github/actionlint.toml".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: configuration_name(&nested, "outer/inner/deep"),
        expected: Some("outer/inner/deep/.github/actionlint.yaml".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: configuration_name(&nested, "outer/plain"),
        expected: Some("outer/plain/.github/actionlint.yaml".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: configuration_name(&nested, "outer"),
        expected: Some("outer/.github/actionlint.yaml".to_owned())
    );
    let outside = InMemoryFileSystem::new()
        .with_file("loose/.github/actionlint.yaml", "{}\n")
        .with_file("loose/deep/workflow.yml", "on: push\n")
        .with_file("bare/actionlint.yaml", "{}\n");
    similar_asserts::assert_eq!(
        actual: configuration_name(&outside, "loose/deep"),
        expected: Some("loose/.github/actionlint.yaml".to_owned())
    );
    similar_asserts::assert_eq!(actual: configuration_name(&outside, "bare"), expected: None);
}

#[test]
fn an_unrequested_cancellation_checks_like_the_command_line_and_a_request_stops_the_check() {
    let file_system = repository(CONFIGURATION);
    let environment = environment(
        &file_system,
        &no_remote_files,
        Some(PathBuf::from("platform-cache")),
    );
    let paths = [PathBuf::from("repo")];
    let settings = CheckSettings::default();
    let requester = AnalysisCancellationRequester::new();
    let checked = check_paths(&environment, &paths, &settings, &requester.cancellation());
    assert!(
        checked
            .as_ref()
            .is_ok_and(|checked| !findings(checked).is_empty())
    );
    similar_asserts::assert_eq!(
        actual: checked,
        expected: check_paths(&environment, &paths, &settings, &AnalysisCancellation::never_cancelled())
    );
    requester.request_cancellation();
    similar_asserts::assert_eq!(
        actual: check_paths(
            &environment,
            &paths,
            &settings,
            &requester.cancellation(),
        ),
        expected: Err(CheckError::Cancelled(AnalysisCancelled))
    );
    similar_asserts::assert_eq!(
        actual: CheckError::Cancelled(AnalysisCancelled).to_string(),
        expected: "the analysis stopped on a cancellation request"
    );
}

const REMOTE_ACTION_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - name: Use the remote action
            uses: octo/act@v1
"#};

const REMOTE_ACTION_WITH_AN_UNNAMED_STEP: &str = indoc! {r#"
    name: Act
    description: Act
    runs:
      using: composite
      steps:
        - run: echo unnamed
          shell: bash
"#};

fn remote_action_files(
    _policy: RemoteFileCachePolicy,
    _directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(InMemoryRemoteRepositoryFiles::new().with_file(
        &RemoteFileLocation {
            revision: RemoteRevision {
                repository: RemoteRepository {
                    host: RemoteRepositoryHost::GitHubDotCom,
                    owner: "octo".to_owned(),
                    name: "act".to_owned(),
                },
                git_ref: "v1".to_owned(),
            },
            path: "action.yml".to_owned(),
        },
        REMOTE_ACTION_WITH_AN_UNNAMED_STEP,
    ))
}

#[test]
fn every_remote_finding_with_plugins_notes_once_that_plugin_rules_skip_remote_documents() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", REMOTE_ACTION_WORKFLOW);
    let reasons = |remote_findings: Option<RemoteFindingVisibility>| {
        let check_settings = CheckSettings {
            plugin_components: vec![step_name_required_plugin_component().path()],
            remote_findings,
            ..CheckSettings::default()
        };
        let checked = check_paths(
            &CheckEnvironment {
                external_rule_provider_loader: &plugins_compiled_in_memory(),
                ..environment(
                    &with_plugin_components(&file_system, &check_settings),
                    &remote_action_files,
                    Some(PathBuf::from("platform-cache")),
                )
            },
            &[PathBuf::from("repo")],
            &check_settings,
            &AnalysisCancellation::never_cancelled(),
        )
        .unwrap();
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness()
            .to_vec()
    };
    similar_asserts::assert_eq!(
        actual: reasons(Some(RemoteFindingVisibility::EveryFinding)),
        expected: [
            "plugin rules run on the project files only, and report nothing in remote actions and reusable workflows"
        ]
    );
    similar_asserts::assert_eq!(actual: reasons(None), expected: Vec::<String>::new());
}

#[test]
fn a_shell_built_from_matrix_keys_takes_the_values_of_one_combination_at_a_time() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            include_str!("fixtures/correlated-matrix-shell-workflow.yml"),
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            include_str!("fixtures/correlated-matrix-shell-configuration.yaml"),
        );
    let checked = check(
        &file_system,
        &CheckSettings {
            plugin_components: vec![host_protocol_probe_plugin_component().path()],
            ..CheckSettings::default()
        },
    )
    .unwrap();
    let unchecked_script_reasons: Vec<String> = checked[0]
        .analysis
        .completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            IncompletenessNote::Reason { reason, .. } => Some(reason.to_owned()),
            IncompletenessNote::Unevaluated { .. } => None,
        })
        .filter(|reason| reason.contains("not checked"))
        .collect();
    similar_asserts::assert_eq!(actual: unchecked_script_reasons, expected: Vec::<String>::new());
}

#[test]
fn without_known_combinations_a_shell_takes_matrix_values_only_when_one_key_varies() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            include_str!("fixtures/matrix-shell-with-unknown-combinations-workflow.yml"),
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            include_str!("fixtures/correlated-matrix-shell-configuration.yaml"),
        );
    let checked = check(
        &file_system,
        &CheckSettings {
            plugin_components: vec![host_protocol_probe_plugin_component().path()],
            ..CheckSettings::default()
        },
    )
    .unwrap();
    let unchecked_scripts: Vec<(String, Vec<(&str, &str)>)> = checked[0]
        .analysis
        .completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            IncompletenessNote::Reason { reason, locations } if reason.contains("not checked") => {
                Some((
                    reason.to_owned(),
                    locations
                        .iter()
                        .map(|location| {
                            text_before_on_the_line_and_text_under_the_span(
                                &checked[0].project,
                                *location,
                            )
                        })
                        .collect(),
                ))
            }
            IncompletenessNote::Reason { .. } | IncompletenessNote::Unevaluated { .. } => None,
        })
        .collect();
    let two_keys = "${{ matrix.program }} ${{ matrix.flags }} {0}";
    similar_asserts::assert_eq!(
        actual: unchecked_scripts,
        expected: [(
            UncheckedScriptReason::ScriptLanguageUnknown(
                UnknownScriptLanguageReason::ShellSetAtRunTime {
                    shell: two_keys.to_owned(),
                }
            )
            .to_string(),
            vec![("shell: ", two_keys)],
        )],
    );
}

#[test]
fn a_script_rule_directive_stays_used_on_a_script_whose_shell_is_set_at_run_time() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            include_str!("fixtures/shell-set-at-run-time-under-a-plugin-rule-directive.yml"),
        );
    let checked = check(
        &file_system,
        &CheckSettings {
            plugin_components: vec![host_protocol_probe_plugin_component().path()],
            ..CheckSettings::default()
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked)
            .into_iter()
            .filter(|(_, rule, _, _)| rule == "unused-suppression")
            .collect::<Vec<_>>(),
        expected: [],
    );
}

#[test]
fn a_default_shell_set_at_run_time_is_noted_once_and_leaves_a_directive_on_a_checked_step_unused() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            include_str!("fixtures/default-shell-set-at-run-time-beside-a-bash-step-directive.yml"),
        );
    let checked = check(
        &file_system,
        &CheckSettings {
            plugin_components: vec![host_protocol_probe_plugin_component().path()],
            ..CheckSettings::default()
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked)
            .into_iter()
            .filter(|(_, rule, _, _)| rule == "unused-suppression")
            .count(),
        expected: 1,
    );
    let shell_notes: Vec<usize> = checked[0]
        .analysis
        .completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            IncompletenessNote::Reason { reason, locations } if reason.contains("not checked") => {
                Some(locations.len())
            }
            IncompletenessNote::Reason { .. } | IncompletenessNote::Unevaluated { .. } => None,
        })
        .collect();
    similar_asserts::assert_eq!(actual: shell_notes, expected: [1]);
}

#[test]
fn a_script_without_a_plugin_is_noted_only_while_a_script_rule_is_enabled() {
    let checked_with = |configuration: Option<&str>| {
        let mut file_system = InMemoryFileSystem::new()
            .with_file("repo/.git/HEAD", "")
            .with_file(
                "repo/.github/workflows/ci.yml",
                include_str!("fixtures/powershell-step-workflow.yml"),
            );
        if let Some(configuration) = configuration {
            file_system = file_system.with_file("repo/.github/actionlint.yaml", configuration);
        }
        let checked = check(
            &file_system,
            &CheckSettings {
                plugin_components: vec![host_protocol_probe_plugin_component().path()],
                ..CheckSettings::default()
            },
        )
        .unwrap();
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness()
            .into_iter()
            .filter(|reason| reason.contains("not checked"))
            .collect::<Vec<String>>()
    };
    similar_asserts::assert_eq!(
        actual: [
            checked_with(None),
            checked_with(Some(include_str!(
                "fixtures/every-script-rule-disabled-configuration.yaml"
            ))),
        ],
        expected: [vec![r#""pwsh": not checked (no plugin)"#.to_owned()], Vec::new()]
    );
}

#[test]
fn the_shells_table_routes_a_custom_shell_to_a_plugin_and_other_scripts_are_noted_unless_an_error_stands_there()
 {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            include_str!("fixtures/shells-table-routing-workflow.yml"),
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            include_str!("fixtures/shells-table-routing-configuration.yaml"),
        );
    let checked = check(
        &file_system,
        &CheckSettings {
            plugin_components: vec![host_protocol_probe_plugin_component().path()],
            ..CheckSettings::default()
        },
    )
    .unwrap();
    let scripts_and_shell_errors: Vec<(String, String)> = checked[0]
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| ["script", "unknown-shell-name"].contains(&diagnostic.code().as_str()))
        .map(|diagnostic| (diagnostic.rule().to_string(), diagnostic.code().to_string()))
        .collect();
    similar_asserts::assert_eq!(
        actual: scripts_and_shell_errors,
        expected: [
            ("misbehaving:report-shell-scripts".to_owned(), "script".to_owned()),
            ("shell-name".to_owned(), "unknown-shell-name".to_owned()),
            ("shell-name".to_owned(), "unknown-shell-name".to_owned()),
            ("shell-name".to_owned(), "unknown-shell-name".to_owned()),
        ]
    );
    let reasons_and_located_texts: Vec<(String, Vec<(&str, &str)>)> = checked[0]
        .analysis
        .completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            IncompletenessNote::Reason { reason, locations } => Some((
                reason.to_owned(),
                locations
                    .iter()
                    .map(|location| {
                        text_before_on_the_line_and_text_under_the_span(
                            &checked[0].project,
                            *location,
                        )
                    })
                    .collect(),
            )),
            IncompletenessNote::Unevaluated { .. } => None,
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: reasons_and_located_texts,
        expected: [
            (
                UncheckedScriptReason::NoProviderReadsLanguage {
                    language: ScriptLanguage::new("pwsh").unwrap(),
                }
                .to_string(),
                vec![("shell: ", "pwsh")],
            ),
            (
                UncheckedScriptReason::ScriptLanguageUnknown(
                    UnknownScriptLanguageReason::UnknownShell {
                        command: "perl {0}".to_owned(),
                    }
                )
                .to_string(),
                vec![("shell: ", "perl {0}")],
            ),
        ]
    );
}

#[test]
fn a_script_without_a_written_shell_stays_noted_beside_an_error_inside_its_step() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: windows-latest
                    steps:
                      - run: Write-Output 1
                        env: {NAME: "${{ nowhere.name }}"}
            "#},
        );
    let checked = check(
        &file_system,
        &CheckSettings {
            plugin_components: vec![host_protocol_probe_plugin_component().path()],
            ..CheckSettings::default()
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: (
            checked[0]
                .analysis
                .diagnostics
                .iter()
                .filter(|diagnostic| {
                    diagnostic.severity() == Severity::Error
                        && diagnostic.rule().namespace().is_none()
                })
                .map(|diagnostic| diagnostic.code().as_str())
                .collect::<Vec<_>>(),
            checked[0]
                .analysis
                .completeness
                .reasons_for_incompleteness()
                .into_iter()
                .filter(|reason| reason.contains("not checked"))
                .collect::<Vec<String>>(),
        ),
        expected: (
            vec!["unknown-variable"],
            vec![
                UncheckedScriptReason::NoProviderReadsLanguage {
                    language: ScriptLanguage::new("pwsh").unwrap(),
                }
                .to_string()
            ],
        )
    );
}

fn checked_with_rshellcheck(workflow: &str, configuration: &str) -> CheckedProject {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", workflow)
        .with_file("repo/.github/actionlint.yaml", configuration);
    let check_settings = CheckSettings {
        plugin_components: vec![rshellcheck_plugin_component().path()],
        ..CheckSettings::default()
    };
    let file_system = with_plugin_components(&file_system, &check_settings);
    let environment = CheckEnvironment {
        external_rule_provider_loader: &WasmtimeRuleProviderLoader::new(
            PluginLimits::default(),
            CompiledComponentStorage::ProcessMemoryAndUserCacheDirectory {
                directory: Path::new(env!("CARGO_TARGET_TMPDIR")).join("rshellcheck-compiled-code"),
            },
        ),
        ..environment(
            &file_system,
            &no_remote_files,
            Some(PathBuf::from("platform-cache")),
        )
    };
    check_paths(
        &environment,
        &[PathBuf::from("repo")],
        &check_settings,
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap()
    .remove(0)
}

#[test]
fn the_first_quote_that_closes_a_run_value_inside_its_text_is_the_only_finding_of_the_file() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: '"${DIR}/fmt" --diff ${{ case(github.ref == 'main', ' --check', '') }} ${{ github.head_ref }}'
              - run: "echo "unquoted" ${{ github.head_ref }}"
    "#};
    let checked = checked_with_rshellcheck(workflow, "lint: {}\n");
    let findings: Vec<(String, String, &str)> = checked
        .analysis
        .diagnostics
        .iter()
        .map(|diagnostic| {
            let origin = diagnostic.origin();
            (
                diagnostic.rule().to_string(),
                diagnostic.code().to_string(),
                checked
                    .project
                    .source(origin.source)
                    .and_then(|source| source.slice(origin.span))
                    .unwrap_or_default(),
            )
        })
        .collect();
    let cause = |quote: &'static str| {
        (
            "syntax-check".to_owned(),
            "quote-closes-scalar-inside-its-text".to_owned(),
            quote,
        )
    };
    similar_asserts::assert_eq!(
        actual: (
            findings,
            checked.analysis.completeness.incomplete_rule_analyses().to_vec()
        ),
        expected: (vec![cause("'")], Vec::new()),
    );
}

type UnevaluatedPlace = (Vec<String>, String);

type RshellcheckFindingsAndUnevaluatedPlaces = (Vec<String>, Vec<UnevaluatedPlace>);

fn rshellcheck_findings_and_unevaluated_places(
    checked: &CheckedProject,
) -> RshellcheckFindingsAndUnevaluatedPlaces {
    let findings = checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.rule().as_str() == "rshellcheck"
                || diagnostic.rule().namespace() == Some("rshellcheck")
        })
        .map(|diagnostic| format!("{}/{}", diagnostic.rule(), diagnostic.code()))
        .collect();
    let places = checked
        .analysis
        .completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            IncompletenessNote::Unevaluated { rules, reason, .. } => Some((
                rules.iter().map(ToString::to_string).collect(),
                reason.explanation.to_owned(),
            )),
            IncompletenessNote::Reason { .. } => None,
        })
        .collect();
    (findings, places)
}

const RSHELLCHECK_PARSE_FAILURE: &str = "cannot check a run script that ShellCheck can't read";
const RSHELLCHECK_SYNTAX_ERRORS: [&str; 3] = [
    "rshellcheck/SC1009",
    "rshellcheck/SC1073",
    "rshellcheck/SC1072",
];
const SHELL_READER_PARSE_FAILURE: &str =
    "cannot check a run script that fails to parse: syntax error: unterminated double quote";

fn unevaluated_by(rules: &[&str], explanation: &str) -> UnevaluatedPlace {
    (
        rules.iter().map(|rule| (*rule).to_owned()).collect(),
        explanation.to_owned(),
    )
}

#[test]
fn a_script_that_fails_to_parse_gets_rshellcheck_findings_and_a_note_of_each_other_rule() {
    let workflow = include_str!("fixtures/unterminated-quote-in-script-workflow.yml");
    let configurations = [
        ("every rule at its default", "lint: {}\n"),
        (
            "rshellcheck disabled",
            include_str!("fixtures/rshellcheck-disabled-configuration.yaml"),
        ),
        (
            "rshellcheck lowered to a warning",
            include_str!("fixtures/rshellcheck-lowered-to-a-warning-configuration.yaml"),
        ),
        (
            "rshellcheck disabled and rshellcheck:errexit-status enabled",
            include_str!(
                "fixtures/rshellcheck-disabled-and-errexit-status-enabled-configuration.yaml"
            ),
        ),
    ];
    let actual: Vec<(&str, RshellcheckFindingsAndUnevaluatedPlaces)> = configurations
        .iter()
        .map(|(case, configuration)| {
            (
                *case,
                rshellcheck_findings_and_unevaluated_places(&checked_with_rshellcheck(
                    workflow,
                    configuration,
                )),
            )
        })
        .collect();
    let built_in_reader = || unevaluated_by(&["invalid-output-file"], SHELL_READER_PARSE_FAILURE);
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            (
                "every rule at its default",
                (
                    RSHELLCHECK_SYNTAX_ERRORS.map(str::to_owned).to_vec(),
                    vec![built_in_reader()]
                )
            ),
            ("rshellcheck disabled", (Vec::new(), vec![built_in_reader()])),
            (
                "rshellcheck lowered to a warning",
                (
                    RSHELLCHECK_SYNTAX_ERRORS.map(str::to_owned).to_vec(),
                    vec![built_in_reader()]
                )
            ),
            (
                "rshellcheck disabled and rshellcheck:errexit-status enabled",
                (
                    Vec::new(),
                    vec![
                        built_in_reader(),
                        unevaluated_by(&["rshellcheck:errexit-status"], RSHELLCHECK_PARSE_FAILURE),
                    ]
                )
            ),
        ]
    );
}

#[test]
fn an_ignore_of_rshellcheck_hides_the_syntax_error_of_a_script() {
    let workflow = include_str!("fixtures/ignored-parse-error-workflow.yml");
    let configuration =
        include_str!("fixtures/rshellcheck-ignored-in-the-workflow-configuration.yaml");
    similar_asserts::assert_eq!(
        actual: rshellcheck_findings_and_unevaluated_places(&checked_with_rshellcheck(
            workflow,
            configuration
        )),
        expected: (Vec::new(), vec![
            unevaluated_by(&["invalid-output-file"], SHELL_READER_PARSE_FAILURE),
            unevaluated_by(&["rshellcheck:errexit-status"], RSHELLCHECK_PARSE_FAILURE),
        ]),
    );
}

#[test]
fn an_ignored_shell_name_error_leaves_the_unchecked_script_note_on_the_shell() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            include_str!("fixtures/unknown-shell-name-workflow.yml"),
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            include_str!("fixtures/shell-name-ignored-in-the-workflow-configuration.yaml"),
        );
    let checked = check(
        &file_system,
        &CheckSettings {
            plugin_components: vec![host_protocol_probe_plugin_component().path()],
            ..CheckSettings::default()
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: checked[0].analysis.completeness.reasons_for_incompleteness(),
        expected: [UncheckedScriptReason::ScriptLanguageUnknown(
            UnknownScriptLanguageReason::UnknownShell {
                command: "bsh".to_owned(),
            }
        )
        .to_string()],
    );
}

#[test]
fn an_ignored_shell_name_error_leaves_no_script_note_while_every_script_rule_is_off() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            include_str!(
                "fixtures/unknown-shell-name-under-script-rules-that-are-off-workflow.yml"
            ),
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            include_str!(
                "fixtures/shell-name-ignored-and-every-script-rule-disabled-configuration.yaml"
            ),
        );
    let checked = check(
        &file_system,
        &CheckSettings {
            plugin_components: vec![host_protocol_probe_plugin_component().path()],
            ..CheckSettings::default()
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: checked[0].analysis.completeness.reasons_for_incompleteness(),
        expected: Vec::<String>::new(),
    );
}

#[test]
fn an_ignore_of_an_rshellcheck_rule_on_a_script_that_fails_to_parse_is_no_unused_suppression() {
    let workflow =
        include_str!("fixtures/rshellcheck-rule-ignore-on-an-unparsable-script-workflow.yml");
    let checked = checked_with_rshellcheck(
        workflow,
        include_str!("fixtures/errexit-status-enabled-configuration.yaml"),
    );
    let unused_suppressions: Vec<String> = checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "unused-suppression")
        .map(|diagnostic| diagnostic.code().to_string())
        .collect();
    similar_asserts::assert_eq!(
        actual: (
            rshellcheck_findings_and_unevaluated_places(&checked),
            unused_suppressions
        ),
        expected: (
            (
                RSHELLCHECK_SYNTAX_ERRORS.map(str::to_owned).to_vec(),
                vec![unevaluated_by(&["invalid-output-file"], SHELL_READER_PARSE_FAILURE)]
            ),
            Vec::<String>::new()
        ),
    );
}

#[test]
fn errexit_status_of_rshellcheck_and_workflow_command_syntax_stay_silent_until_the_configuration_enables_them()
 {
    let workflow = include_str!("fixtures/errexit-status-and-workflow-command-syntax-workflow.yml");
    let opt_in_codes = |configuration: &str| -> Vec<(String, String)> {
        checked_with_rshellcheck(workflow, configuration)
            .analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.rule().namespace() == Some("rshellcheck")
                    || diagnostic.rule().as_str() == "workflow-command-syntax"
            })
            .map(|diagnostic| (diagnostic.rule().to_string(), diagnostic.code().to_string()))
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: [
            opt_in_codes("lint: {}\n"),
            opt_in_codes(include_str!(
                "fixtures/errexit-status-and-workflow-command-syntax-enabled-configuration.yaml"
            )),
        ],
        expected: [
            Vec::new(),
            vec![
                (
                    "workflow-command-syntax".to_owned(),
                    "unknown-workflow-command".to_owned()
                ),
                (
                    "rshellcheck:errexit-status".to_owned(),
                    "status-read-after-errexit-command".to_owned()
                ),
            ],
        ]
    );
}

fn fixture_findings(workflow: &str, configuration: &str) -> Vec<Finding> {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", workflow)
        .with_file("repo/.github/actionlint.yaml", configuration);
    findings(&check(&file_system, &CheckSettings::default()).unwrap())
}

const VARIABLE_AND_SECRET_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo
            env:
              A: ${{ vars.BAR }}
              B: ${{ secrets.BAR }}
"#};

fn checked_fixture(workflow: &str, configuration: &str) -> CheckedProject {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", workflow)
        .with_file("repo/.github/actionlint.yaml", configuration);
    check(&file_system, &CheckSettings::default())
        .unwrap()
        .remove(0)
}

#[test]
fn invalid_repository_variables_and_secrets_are_configuration_errors() {
    similar_asserts::assert_eq!(
        actual: configuration_findings(&checked_fixture(
            VARIABLE_AND_SECRET_WORKFLOW,
            "repository: {variables: {BAR: 1}, secrets: {BAR: x}}\n",
        )),
        expected: [
            (
                "invalid-configuration-value",
                Severity::Error,
                "repository: {variables: {BAR: ",
                "1"
            ),
            (
                "invalid-configuration-value",
                Severity::Error,
                "repository: {variables: {BAR: 1}, secrets: ",
                "{BAR: x}"
            ),
        ],
    );
    similar_asserts::assert_eq!(
        actual: configuration_findings(&checked_fixture(
            VARIABLE_AND_SECRET_WORKFLOW,
            "repository: {variables: null, secrets: null}\n",
        )),
        expected: [],
    );
}

const TIMEOUT_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      short:
        runs-on: ubuntu-latest
        timeout-minutes: 1
        steps:
          - run: echo
      long:
        runs-on: ubuntu-latest
        timeout-minutes: 120
        steps:
          - run: echo
      inside:
        runs-on: ubuntu-latest
        timeout-minutes: 30
        steps:
          - run: echo
      computed:
        runs-on: ubuntu-latest
        timeout-minutes: ${{ fromJSON(vars.TIMEOUT) }}
        steps:
          - run: echo
"#};

#[test]
fn invalid_job_timeout_bounds_are_configuration_errors() {
    const INVALID_VALUE: &str = "invalid-configuration-value";
    for (options, code, text_before_on_the_line, text_under_the_span) in [
        (
            "{ min-minutes: 0 }",
            INVALID_VALUE,
            "options: { min-minutes: ",
            "0",
        ),
        (
            "{ max-minutes: .inf }",
            INVALID_VALUE,
            "options: { max-minutes: ",
            ".inf",
        ),
        (
            "{ max-minutes: soon }",
            INVALID_VALUE,
            "options: { max-minutes: ",
            "soon",
        ),
        (
            "{ min-minutes: 90, max-minutes: 60 }",
            INVALID_VALUE,
            "options: { min-minutes: ",
            "90",
        ),
        ("5", INVALID_VALUE, "options: ", "5"),
        (
            "{ minutes: 5 }",
            "unknown-configuration-key",
            "options: { ",
            "minutes",
        ),
    ] {
        let checked = checked_fixture(
            TIMEOUT_WORKFLOW,
            &formatdoc!(
                r#"
                    lint:
                      rules:
                        conventions:
                          job-timeout:
                            level: on
                            options: {options}
                "#
            ),
        );
        similar_asserts::assert_eq!(
            actual: configuration_findings(&checked),
            expected: [(
                code,
                Severity::Error,
                text_before_on_the_line,
                text_under_the_span
            )],
            "{options}"
        );
    }
}

#[test]
fn the_suspicious_expression_rules_of_the_go_fixtures_report_only_when_their_configuration_enables_them()
 {
    let cases = [
        (
            include_str!("../../../../tests/fixtures/go-codes/coercion/coercion-comparison.yml"),
            include_str!(
                "../../../../tests/fixtures/go-codes/coercion/coercion-comparison.config.yml"
            ),
            "coercion",
            "comparison-relies-on-coercion",
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/coercion/coercion-string-argument.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/coercion/coercion-string-argument.config.yml"
            ),
            "coercion",
            "argument-converted-to-string",
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/string-conditions/string-conditions.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/string-conditions/string-conditions.config.yml"
            ),
            "string-conditions",
            "bare-string-condition",
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/case-insensitive-conditions/case-insensitive-conditions.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/case-insensitive-conditions/case-insensitive-conditions.config.yml"
            ),
            "case-insensitive-conditions",
            "case-insensitive-identity-comparison",
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/mixed-type-comparisons/mixed-type-comparisons.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/mixed-type-comparisons/mixed-type-comparisons.config.yml"
            ),
            "mixed-type-comparisons",
            "string-compared-with-number-or-boolean",
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/mixed-type-matrix-filters/mixed-type-matrix-filters.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/mixed-type-matrix-filters/mixed-type-matrix-filters.config.yml"
            ),
            "mixed-type-matrix-filters",
            "matrix-filter-compares-different-types",
        ),
    ];
    for (workflow, configuration, rule, code) in cases {
        let of_rule = |configuration: &str| -> Vec<Finding> {
            fixture_findings(workflow, configuration)
                .into_iter()
                .filter(|finding| finding.1 == rule || finding.1 == "configuration")
                .collect()
        };
        similar_asserts::assert_eq!(
            actual: of_rule(configuration),
            expected: [finding(CI, rule, code, Severity::Warning)],
            "{rule}"
        );
        let without_the_rule = "lint: {}\n";
        similar_asserts::assert_eq!(actual: of_rule(without_the_rule), expected: [], "{rule}");
    }
}

const DOCKER_ACTION_ON_WINDOWS_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      windows:
        runs-on: windows-latest
        steps:
          - uses: docker://alpine:3
"#};

#[test]
fn two_project_roots_in_one_check_each_apply_their_own_configuration_file() {
    let file_system = InMemoryFileSystem::new()
        .with_file("configured/.git/HEAD", "")
        .with_file(
            "configured/.github/workflows/ci.yml",
            DOCKER_ACTION_ON_WINDOWS_WORKFLOW,
        )
        .with_file(
            "configured/.github/actionlint.yaml",
            indoc! {r#"
                lint:
                  rules:
                    correctness:
                      container-action-runner: warn
            "#},
        )
        .with_file("unconfigured/.git/HEAD", "")
        .with_file(
            "unconfigured/.github/workflows/ci.yml",
            DOCKER_ACTION_ON_WINDOWS_WORKFLOW,
        );
    let checked = check_paths(
        &environment(
            &file_system,
            &no_remote_files,
            Some(PathBuf::from("platform-cache")),
        ),
        &[
            PathBuf::from("configured"),
            PathBuf::from("unconfigured/.github/workflows/ci.yml"),
        ],
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [
            finding(
                "configured/.github/workflows/ci.yml",
                "container-action-runner",
                "container-action-on-runner-without-linux",
                Severity::Warning
            ),
            finding(
                "unconfigured/.github/workflows/ci.yml",
                "container-action-runner",
                "container-action-on-runner-without-linux",
                Severity::Error
            ),
        ],
    );
}

#[test]
fn a_location_label_names_the_file_the_line_and_the_column_in_characters() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/actionlint.yaml",
            indoc! {r#"
                lint: { remote-findings: all }
                network: { cache-directory: cachés, offline: true }
            "#},
        );
    let settings = effective_settings(
        &file_system,
        Path::new("repo"),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    let loaded = settings.configuration.as_ref().unwrap();
    similar_asserts::assert_eq!(
        actual: [
            settings.remote_findings.origin,
            settings.cache_directory.origin,
            settings.network_access.origin,
        ]
        .map(|origin| match origin {
            SettingOrigin::ConfigurationFile { span } => Some(loaded.location_label(span)),
            SettingOrigin::BuiltInDefault | SettingOrigin::CheckSettings => None,
        }),
        expected: [
            Some("repo/.github/actionlint.yaml:1:26".to_owned()),
            Some("repo/.github/actionlint.yaml:2:29".to_owned()),
            Some("repo/.github/actionlint.yaml:2:46".to_owned()),
        ],
    );
    let after_the_end_of_the_file = Span::empty_at(ByteOffset::new(1000));
    let first_byte_of_the_accented_letter = loaded.source.text().find('é').unwrap();
    let inside_the_two_bytes_of_the_accented_letter =
        Span::empty_at(ByteOffset::from_usize(first_byte_of_the_accented_letter + 1).unwrap());
    similar_asserts::assert_eq!(
        actual: [
            after_the_end_of_the_file,
            inside_the_two_bytes_of_the_accented_letter
        ]
        .map(|span| loaded.location_label(span)),
        expected: [
            "repo/.github/actionlint.yaml",
            "repo/.github/actionlint.yaml"
        ],
    );
}

#[test]
fn the_lint_settings_of_the_configuration_file_resolve_against_the_declared_rules() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/actionlint.yaml",
            indoc! {r#"
                lint:
                  rules:
                    correctness:
                      deprecated-commands: warn
                    disable: [cron-schedule, no-such-rule]
                ignores:
                  - rule: empty-run
                    file: .github/workflows/ci.yml
            "#},
        );
    let settings = effective_settings(
        &file_system,
        Path::new("repo"),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    let declarations = builtin_rule_set().unwrap().declarations();
    let configuration_source = SourceId::new(7);
    let resolved = resolved_lint_settings(&settings, configuration_source, &declarations).unwrap();
    let defaults = builtin_rule_enablement().unwrap();
    similar_asserts::assert_eq!(
        actual: &resolved.enablement,
        expected: &defaults
            .clone()
            .with_state(
                RuleId::new("deprecated-commands").unwrap(),
                RuleState::EnabledWithSeverity(Severity::Warning)
            )
            .with_state(RuleId::new("cron-schedule").unwrap(), RuleState::Disabled),
    );
    similar_asserts::assert_eq!(
        actual: &resolved.permission,
        expected: &SuppressionPermission::Allowed,
    );
    let loaded = settings.configuration.as_ref().unwrap();
    similar_asserts::assert_eq!(
        actual: resolved
            .rule_state_origins
            .iter()
            .map(|(rule, span)| (rule.as_str(), loaded.source.slice(*span)))
            .collect::<Vec<_>>(),
        expected: [
            ("cron-schedule", Some("cron-schedule")),
            ("deprecated-commands", Some("warn")),
        ],
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .configured_ignores
            .iter()
            .map(|ignore| (
                ignore.declared_at.source,
                loaded.source.slice(ignore.declared_at.span)
            ))
            .collect::<Vec<_>>(),
        expected: [(
            configuration_source,
            Some("rule: empty-run\n    file: .github/workflows/ci.yml")
        )],
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .problems
            .iter()
            .map(|problem| (problem.kind.code(), loaded.source.slice(problem.span)))
            .collect::<Vec<_>>(),
        expected: [("unknown-configured-rule", Some("no-such-rule"))],
    );
    let without_configuration = effective_settings(
        &InMemoryFileSystem::new().with_file("repo/.git/HEAD", ""),
        Path::new("repo"),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: resolved_lint_settings(&without_configuration, configuration_source, &declarations),
        expected: Ok(ResolvedLintSettings {
            enablement: defaults,
            permission: SuppressionPermission::Allowed,
            configured_ignores: Vec::new(),
            rule_state_origins: BTreeMap::new(),
            code_state_origins: BTreeMap::new(),
            problems: Vec::new(),
        }),
    );
}

#[test]
fn the_configuration_file_alone_is_checked_for_its_problems() {
    let declarations = builtin_rule_set().unwrap().declarations();
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/actionlint.yaml",
            indoc! {r#"
                mystery: 1
            "#},
        );
    let settings = effective_settings(
        &file_system,
        Path::new("repo"),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    let checked = check_configuration_file(&settings, &declarations).unwrap();
    similar_asserts::assert_eq!(
        actual: checked.as_slice().iter().map(findings_of_one_project).collect::<Vec<_>>(),
        expected: [vec![finding(
            CONFIGURATION_FILE,
            "configuration",
            "unknown-configuration-key",
            Severity::Warning
        )]],
    );
    let without_configuration = effective_settings(
        &InMemoryFileSystem::new().with_file("repo/.git/HEAD", ""),
        Path::new("repo"),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: check_configuration_file(&without_configuration, &declarations),
        expected: Ok(None),
    );
}

fn findings_of_one_project(checked: &CheckedProject) -> Vec<Finding> {
    findings(std::slice::from_ref(checked))
}

const SELF_HOSTED_TPU_WORKFLOW: &str = indoc! {r#"
    on: push
    jobs:
      build:
        runs-on: [self-hosted, linux, tpu]
        steps:
          - run: echo hi
"#};

fn runner_snapshot_of_scope(scope: &str) -> String {
    format!(
        r#"{{"content": {{"runners": [{{"name": "builder", "labels": ["self-hosted", "linux", "gpu"]}}]}}, "scope": "{scope}", "freshness": "fresh", "complete": true}}"#
    )
}

#[test]
fn the_runner_host_inputs_give_the_project_its_assessment_date_and_runner_inventory() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(CI, SELF_HOSTED_TPU_WORKFLOW);
    let with_inputs = |runner_host_inputs: RunnerHostInputs| {
        check(
            &file_system,
            &CheckSettings {
                runner_host_inputs,
                ..CheckSettings::default()
            },
        )
    };
    let assessment_date = CalendarDate::parse("2026-12-08");
    let from_snapshot = with_inputs(RunnerHostInputs {
        assessment_date,
        provider: RunnerProviderChoice::RunnerInventorySnapshot,
        scope: Some("octo-org/example".to_owned()),
        snapshot_text: Some(runner_snapshot_of_scope("octo-org/example")),
        ..RunnerHostInputs::default()
    })
    .unwrap();
    similar_asserts::assert_eq!(
        actual: (
            from_snapshot[0].project.assessment_date(),
            findings(&from_snapshot)
                .into_iter()
                .filter(|(_, rule, _, _)| rule == "runner-label")
                .collect::<Vec<_>>(),
        ),
        expected: (
            assessment_date,
            vec![finding(CI, "runner-label", "no-runner-matches-inventory", Severity::Error)],
        ),
    );
    let without_scope = with_inputs(RunnerHostInputs {
        provider: RunnerProviderChoice::RunnerInventorySnapshot,
        snapshot_text: Some(runner_snapshot_of_scope("repo")),
        ..RunnerHostInputs::default()
    })
    .unwrap();
    let from_github_labels = with_inputs(RunnerHostInputs::default()).unwrap();
    similar_asserts::assert_eq!(
        actual: [
            without_scope[0].project.runner_provider().clone(),
            from_github_labels[0].project.runner_provider().clone(),
        ],
        expected: [
            RunnerProvider::RunnerInventory(
                parse_runner_snapshot(&runner_snapshot_of_scope("repo"), "repo").unwrap()
            ),
            RunnerProvider::GitHubRunnerLabels,
        ],
    );
}

#[test]
fn a_runner_snapshot_of_another_scope_fails_the_check() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(CI, SELF_HOSTED_TPU_WORKFLOW);
    similar_asserts::assert_eq!(
        actual: check(
            &file_system,
            &CheckSettings {
                runner_host_inputs: RunnerHostInputs {
                    provider: RunnerProviderChoice::RunnerInventorySnapshot,
                    snapshot_text: Some(runner_snapshot_of_scope("octo-org/example")),
                    ..RunnerHostInputs::default()
                },
                ..CheckSettings::default()
            },
        )
        .map(|_| ()),
        expected: Err(CheckError::RunnerSnapshot(RunnerSnapshotProblem::ScopeMismatch {
            snapshot_scope: "octo-org/example".to_owned(),
            requested_scope: "repo".to_owned(),
        })),
    );
}

#[test]
fn the_service_of_the_command_line_replaces_the_service_of_the_configuration_file() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            CI,
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: [self-hosted, linux, arm]
                    steps:
                      - run: echo ok
            "#},
        )
        .with_file(
            CONFIGURATION_FILE,
            indoc! {r#"
                repository:
                  service: ghes
            "#},
        );
    let runner_support = |service: Option<WorkflowService>| {
        findings(
            &check(
                &file_system,
                &CheckSettings {
                    runner_host_inputs: RunnerHostInputs {
                        assessment_date: CalendarDate::parse("2026-12-08"),
                        service,
                        ..RunnerHostInputs::default()
                    },
                    ..CheckSettings::default()
                },
            )
            .unwrap(),
        )
        .into_iter()
        .filter(|(_, rule, _, _)| rule == "runner-support")
        .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [runner_support(None), runner_support(Some(WorkflowService::GitHubCom))],
        expected: [
            Vec::new(),
            vec![finding(CI, "runner-support", "unsupported", Severity::Warning)],
        ],
    );
}

#[test]
fn a_runner_target_without_a_provider_fails_a_check_of_a_job_with_runs_on_only() {
    let custom_target = CheckSettings {
        runner_host_inputs: RunnerHostInputs {
            target: RunnerTarget::Other("custom".to_owned()),
            ..RunnerHostInputs::default()
        },
        ..CheckSettings::default()
    };
    let with_runs_on = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(CI, SELF_HOSTED_TPU_WORKFLOW);
    let with_a_call_only = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            CI,
            indoc! {r#"
                on: push
                jobs:
                  call:
                    uses: ./.github/workflows/called.yml
            "#},
        );
    similar_asserts::assert_eq!(
        actual: [
            check(&with_runs_on, &custom_target).map(|_| ()),
            check(&with_a_call_only, &custom_target).map(|_| ()),
        ],
        expected: [
            Err(CheckError::NoRunnerProviderForTarget {
                target: "custom".to_owned(),
            }),
            Ok(()),
        ],
    );
}
fn enforced_policy_layer(policies: &[(&str, &str)]) -> String {
    let entries: String = policies
        .iter()
        .map(|(id, description)| {
            format!(
                "      - {{ id: {id}, description: {description}, match: {{ subjects: [runners], events: [support-ends] }}, notifications: [{{ starts: {{ before: 90d }}, severity: warning }}] }}\n"
            )
        })
        .collect();
    formatdoc! {r#"
        lint:
          lifecycle:
            policies:
        {entries}"#}
}

fn enforced_policies_of(
    file_system: &InMemoryFileSystem,
    files: &[&str],
) -> Result<Vec<(String, String)>, ConfigurationLoadError> {
    effective_settings(
        file_system,
        Path::new("repo"),
        &CheckSettings {
            configuration: ConfigurationChoice::NoConfiguration,
            enforced_lifecycle_policy_files: files.iter().map(PathBuf::from).collect(),
            ..CheckSettings::default()
        },
        None,
    )
    .map(|settings| {
        settings
            .builtin_rule_inputs(&RuleEnablement::default())
            .unwrap()
            .enforced_lifecycle_policies
            .into_iter()
            .map(|policy| (policy.id, policy.description))
            .collect()
    })
}

/// The chain follows `TestEnforcedLifecycleChains` of the Go implementation.
///
/// - [`enforced_lifecycle_test.go`, lines 19 to 64][go-chains]
///
/// [go-chains]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle_test.go#L19-L64
#[test]
fn enforced_policy_files_and_their_extends_chains_feed_the_rule_inputs_without_a_configuration() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "shared/base.yml",
            enforced_policy_layer(&[("shared", "base"), ("base-only", "inherited")]),
        )
        .with_file(
            "policies/child.yml",
            format!(
                "extends: [../shared/base.yml]\n{}",
                enforced_policy_layer(&[("shared", "replacement"), ("child-only", "child")])
            ),
        )
        .with_file(
            "second.yml",
            enforced_policy_layer(&[("shared", "independent")]),
        );
    let owned = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(id, description)| ((*id).to_owned(), (*description).to_owned()))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: enforced_policies_of(&file_system, &["policies/child.yml", "second.yml"]).unwrap(),
        expected: owned(&[
            ("shared", "replacement"),
            ("base-only", "inherited"),
            ("child-only", "child"),
            ("shared", "independent"),
        ]),
    );
}

/// The cases follow `TestEnforcedLifecycleRejectsInvalidLayers` of the Go implementation.
///
/// - [`enforced_lifecycle_test.go`, lines 70 to 95][go-invalid]
///
/// [go-invalid]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle_test.go#L70-L95
#[test]
fn an_enforced_policy_file_that_cannot_be_read_or_declares_no_policy_stops_the_check() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("empty-base.yml", "{}")
        .with_file("empty-chain.yml", "extends: [empty-base.yml]")
        .with_file("unknown-root.yml", "tools: {}")
        .with_file("loop-a.yml", "extends: [loop-b.yml]")
        .with_file("loop-b.yml", "extends: [loop-a.yml]")
        .with_file("missing-base.yml", "extends: [missing.yml]")
        .with_file(
            "policy.ini",
            enforced_policy_layer(&[("ini", "read as YAML")]),
        );
    let problem = |file: &str| match enforced_policies_of(&file_system, &[file]) {
        Err(ConfigurationLoadError::EnforcedLifecyclePolicy(error)) => {
            Some((error.address, error.problem))
        }
        Ok(_)
        | Err(
            ConfigurationLoadError::Unreadable(_)
            | ConfigurationLoadError::NotAFile(_)
            | ConfigurationLoadError::UnknownFormat(_)
            | ConfigurationLoadError::TooLarge(_),
        ) => None,
    };
    similar_asserts::assert_eq!(
        actual: enforced_policies_of(&file_system, &["policy.ini"]).unwrap(),
        expected: vec![("ini".to_owned(), "read as YAML".to_owned())],
    );
    let unreadable = |file: &str| match problem(file) {
        Some((path, EnforcedLifecyclePolicyProblem::Unreadable(_))) => Some(path),
        Some(_) | None => None,
    };
    similar_asserts::assert_eq!(
        actual: (
            problem("empty-chain.yml"),
            problem("unknown-root.yml"),
            problem("loop-a.yml"),
            problem("https://example.com/policy.yml"),
            problem("http://example.com/policy.yml"),
            unreadable("missing-base.yml"),
            unreadable("missing.yml"),
        ),
        expected: (
            Some((
                "empty-chain.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::NoPolicies
            )),
            Some((
                "unknown-root.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::InvalidSetting {
                    line: 1,
                    column: 1,
                    kind: Box::new(ConfigurationProblemKind::UnknownKey {
                        path: SettingPath::root().key("tools"),
                    }),
                }
            )),
            Some((
                "loop-a.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::CyclicExtends
            )),
            Some((
                "https://example.com/policy.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::NotDownloaded
            )),
            Some((
                "http://example.com/policy.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::InvalidAddress
            )),
            Some("missing.yml".to_owned()),
            Some("missing.yml".to_owned()),
        ),
    );
    similar_asserts::assert_eq!(
        actual: [
            enforced_policies_of(&file_system, &["empty-chain.yml"])
                .unwrap_err()
                .to_string(),
            enforced_policies_of(&file_system, &["unknown-root.yml"])
                .unwrap_err()
                .to_string(),
        ],
        expected: [
            "empty-chain.yml: the enforced lifecycle policy file declares no policies",
            "unknown-root.yml:1:1: setting \"tools\" is not a configuration setting",
        ],
    );
}

struct RecordedPolicyServer {
    answers: BTreeMap<String, Result<HttpResponse, HttpFailure>>,
    requests: RefCell<Vec<HttpGetRequest>>,
}

impl RecordedPolicyServer {
    fn answering(answers: Vec<(&str, Result<HttpResponse, HttpFailure>)>) -> Self {
        Self {
            answers: answers
                .into_iter()
                .map(|(url, answer)| (url.to_owned(), answer))
                .collect(),
            requests: RefCell::new(Vec::new()),
        }
    }
}

impl HttpClient for RecordedPolicyServer {
    fn get(&self, request: &HttpGetRequest) -> Result<HttpResponse, HttpFailure> {
        self.requests.borrow_mut().push(request.clone());
        self.answers
            .get(&request.url)
            .cloned()
            .unwrap_or(Ok(HttpResponse {
                status: 404,
                media_type: None,
                body: HttpResponseBody::Received(Vec::new()),
            }))
    }
}

fn served(text: &str) -> Result<HttpResponse, HttpFailure> {
    Ok(HttpResponse {
        status: 200,
        media_type: Some("text/yaml".to_owned()),
        body: HttpResponseBody::Received(text.as_bytes().to_vec()),
    })
}

/// The chain follows `TestEnforcedLifecycleRemoteSourcesUseReader` of the Go implementation: a
/// relative base of a remote policy resolves against its URL.
///
/// - [`enforced_lifecycle_test.go`, lines 97 to 118][go-remote]
///
/// [go-remote]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle_test.go#L97-L118
#[test]
fn an_https_policy_and_its_extends_chain_are_downloaded_before_the_check_and_read_from_there() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "local.yml",
            "extends: ['https://example.com/policy/child.yml']\n",
        );
    let server = RecordedPolicyServer::answering(vec![
        (
            "https://example.com/policy/child.yml",
            served(indoc! {r#"
                $schema: https://example.com/schema.json
                extends: [base.yml]
            "#}),
        ),
        (
            "https://example.com/policy/base.yml",
            served(&enforced_policy_layer(&[("remote", "remote")])),
        ),
    ]);
    let addresses = [
        PathBuf::from("local.yml"),
        PathBuf::from("https://example.com/policy/child.yml"),
    ];
    let downloaded = acquire_enforced_lifecycle_policies(
        &file_system,
        PolicyNetworkAccess::Online(&server),
        None,
        &addresses,
    )
    .unwrap()
    .documents;
    let policies = effective_settings(
        &file_system,
        Path::new("repo"),
        &CheckSettings {
            configuration: ConfigurationChoice::NoConfiguration,
            enforced_lifecycle_policy_files: addresses.to_vec(),
            downloaded_enforced_lifecycle_policies: downloaded,
            ..CheckSettings::default()
        },
        None,
    )
    .unwrap()
    .builtin_rule_inputs(&RuleEnablement::default())
    .unwrap()
    .enforced_lifecycle_policies;
    similar_asserts::assert_eq!(
        actual: (
            policies
                .iter()
                .map(|policy| (policy.id.as_str(), policy.origin.as_str()))
                .collect::<Vec<_>>(),
            server
                .requests
                .borrow()
                .iter()
                .map(|request| (request.url.as_str(), request.body_limit_in_bytes))
                .collect::<Vec<_>>(),
        ),
        expected: (
            vec![
                ("remote", "https://example.com/policy/base.yml"),
                ("remote", "https://example.com/policy/base.yml"),
            ],
            vec![
                ("https://example.com/policy/child.yml", 4 << 20),
                ("https://example.com/policy/base.yml", 4 << 20),
            ],
        ),
    );
}

/// A download that does not answer 200 with a body of at most 4 MiB fails, as `readHTTPS` of the
/// Go implementation fails.
///
/// - [`reader.go`, lines 125 to 156][read-https]
///
/// [read-https]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/reader.go#L125-L156
#[test]
fn an_https_policy_that_does_not_download_stops_the_check_and_a_remote_base_stays_remote() {
    let file_system = InMemoryFileSystem::new();
    let server = RecordedPolicyServer::answering(vec![
        (
            "https://example.com/large.yml",
            Ok(HttpResponse {
                status: 200,
                media_type: None,
                body: HttpResponseBody::ExceedsLimit,
            }),
        ),
        (
            "https://example.com/broken.yml",
            Err(HttpFailure {
                detail: "connection reset".to_owned(),
            }),
        ),
        (
            "https://example.com/binary.yml",
            Ok(HttpResponse {
                status: 200,
                media_type: None,
                body: HttpResponseBody::Received(vec![0xff]),
            }),
        ),
        (
            "https://example.com/policy/escape.yml",
            served("extends: [../../local.yml]\n"),
        ),
        (
            "https://example.com/policy/fragment.yml",
            served("extends: ['base.yml#part']\n"),
        ),
    ]);
    let problem = |address: &str| {
        acquire_enforced_lifecycle_policies(
            &file_system,
            PolicyNetworkAccess::Online(&server),
            None,
            &[PathBuf::from(address)],
        )
        .map(|acquired| acquired.documents)
        .map_err(|error| (error.address, error.problem))
    };
    similar_asserts::assert_eq!(
        actual: [
            problem("https://example.com/missing.yml"),
            problem("https://example.com/large.yml"),
            problem("https://example.com/broken.yml"),
            problem("https://example.com/binary.yml"),
            problem("https://example.com/policy/escape.yml"),
            problem("https://example.com/policy/fragment.yml"),
            problem("https://user@example.com/policy.yml"),
        ],
        expected: [
            Err((
                "https://example.com/missing.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::DownloadStatus(404),
            )),
            Err((
                "https://example.com/large.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::DownloadTooLarge,
            )),
            Err((
                "https://example.com/broken.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::DownloadFailed("connection reset".to_owned()),
            )),
            Err((
                "https://example.com/binary.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::NotText,
            )),
            Err((
                "https://example.com/local.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::DownloadStatus(404),
            )),
            Err((
                "base.yml#part".to_owned(),
                EnforcedLifecyclePolicyProblem::InvalidAddress,
            )),
            Err((
                "https://user@example.com/policy.yml".to_owned(),
                EnforcedLifecyclePolicyProblem::InvalidAddress,
            )),
        ],
    );
    similar_asserts::assert_eq!(
        actual: problem("https://example.com/missing.yml").map_err(|(address, problem)| {
            actionlint::EnforcedLifecyclePolicyError { address, problem }.to_string()
        }),
        expected: Err(
            "https://example.com/missing.yml: the enforced lifecycle policy download returned HTTP 404"
                .to_owned()
        ),
    );
}

/// Answers each read from `answers`, records each write, and fails a write with `write_failure`.
#[derive(Default)]
struct RecordedDocumentCache {
    answers: BTreeMap<String, Result<CachedDocument, DownloadedDocumentCacheFailure>>,
    write_failure: Option<DownloadedDocumentCacheFailure>,
    read_limits_in_bytes: RefCell<Vec<u64>>,
    writes: RefCell<Vec<(String, String)>>,
}

impl DownloadedDocumentCache for RecordedDocumentCache {
    fn read(
        &self,
        address: &str,
        limit_in_bytes: u64,
    ) -> Result<CachedDocument, DownloadedDocumentCacheFailure> {
        self.read_limits_in_bytes.borrow_mut().push(limit_in_bytes);
        self.answers
            .get(address)
            .cloned()
            .unwrap_or(Ok(CachedDocument::NotCached))
    }

    fn write(&self, address: &str, text: &str) -> Result<(), DownloadedDocumentCacheFailure> {
        self.writes
            .borrow_mut()
            .push((address.to_owned(), text.to_owned()));
        self.write_failure.clone().map_or(Ok(()), Err)
    }
}

#[test]
fn an_offline_check_reads_a_cached_policy_and_each_other_answer_of_the_cache_stops_it() {
    let failure = DownloadedDocumentCacheFailure {
        detail: "denied".to_owned(),
    };
    let policy = enforced_policy_layer(&[("remote", "remote")]);
    let cache = RecordedDocumentCache {
        answers: [
            ("found", Ok(CachedDocument::Found(policy.into_bytes()))),
            ("binary", Ok(CachedDocument::Found(vec![0xff]))),
            ("large", Ok(CachedDocument::ExceedsLimit)),
            ("unreadable", Err(failure)),
        ]
        .into_iter()
        .map(|(name, answer)| (format!("https://example.com/{name}.yml"), answer))
        .collect(),
        ..RecordedDocumentCache::default()
    };
    let problem = |name: &str| {
        acquire_enforced_lifecycle_policies(
            &InMemoryFileSystem::new(),
            PolicyNetworkAccess::Offline,
            Some(&cache),
            &[PathBuf::from(format!("https://example.com/{name}.yml"))],
        )
        .map(|acquired| acquired.cache_warnings)
        .map_err(|error| error.problem)
    };
    similar_asserts::assert_eq!(
        actual: ["found", "binary", "large", "unreadable", "missing"].map(problem),
        expected: [
            Ok(Vec::new()),
            Err(EnforcedLifecyclePolicyProblem::NotText),
            Err(EnforcedLifecyclePolicyProblem::CachedTooLarge),
            Err(EnforcedLifecyclePolicyProblem::CacheUnreadable("denied".to_owned())),
            Err(EnforcedLifecyclePolicyProblem::NotCachedWhileOffline(
                "https://example.com/missing.yml".to_owned()
            )),
        ],
    );
    similar_asserts::assert_eq!(
        actual: cache.read_limits_in_bytes.into_inner(),
        expected: vec![4 << 20; 5],
    );
}

/// Without a cached copy, an offline check fails with a message that names the address without
/// its query, as the message of the Go implementation does.
///
/// - [`session.go`, lines 75 to 81][go-missing]
///
/// [go-missing]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/integrations/network/session.go#L75-L81
#[test]
fn an_offline_check_without_a_cached_policy_or_without_a_cache_names_the_address_that_is_missing() {
    let empty_cache = RecordedDocumentCache::default();
    let error = |cache: Option<&dyn DownloadedDocumentCache>, address: &str| {
        acquire_enforced_lifecycle_policies(
            &InMemoryFileSystem::new(),
            PolicyNetworkAccess::Offline,
            cache,
            &[PathBuf::from(address)],
        )
        .unwrap_err()
    };
    similar_asserts::assert_eq!(
        actual: error(
            Some(&empty_cache),
            "https://example.org/missing.yml?ref=main",
        )
        .to_string(),
        expected: "https://example.org/missing.yml is not cached: network access is disabled",
    );
    similar_asserts::assert_eq!(
        actual: error(None, "https://example.com/policy.yml").problem,
        expected: EnforcedLifecyclePolicyProblem::NotCachedWhileOffline(
            "https://example.com/policy.yml".to_owned()
        ),
    );
}

#[test]
fn a_download_goes_into_the_cache_under_its_address_and_a_failed_write_is_a_warning() {
    let address = "https://example.com/policy.yml?ref=main";
    let policy = enforced_policy_layer(&[("remote", "remote")]);
    let server = RecordedPolicyServer::answering(vec![(address, served(&policy))]);
    let acquired_with = |write_failure| {
        let cache = RecordedDocumentCache {
            write_failure,
            ..RecordedDocumentCache::default()
        };
        let acquired = acquire_enforced_lifecycle_policies(
            &InMemoryFileSystem::new(),
            PolicyNetworkAccess::Online(&server),
            Some(&cache),
            &[PathBuf::from(address)],
        )
        .unwrap();
        (acquired, cache.writes.into_inner())
    };
    let (kept, writes) = acquired_with(None);
    let (not_kept, _) = acquired_with(Some(DownloadedDocumentCacheFailure {
        detail: "denied".to_owned(),
    }));
    similar_asserts::assert_eq!(
        actual: (
            writes,
            kept.cache_warnings,
            not_kept.cache_warnings,
            not_kept.documents == kept.documents,
        ),
        expected: (
            vec![(address.to_owned(), policy.clone())],
            Vec::new(),
            vec!["Could not cache configuration https://example.com/policy.yml: denied".to_owned()],
            true,
        ),
    );
}
