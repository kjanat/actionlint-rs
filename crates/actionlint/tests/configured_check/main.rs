use actionlint::RepositoryFileScope;
use indoc::{formatdoc, indoc};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use actionlint::diagnostic::Severity;
use actionlint::{
    AnalysisCancellationRequester, AnalysisCancelled, CONFIGURATION_VARIABLE, CheckEnvironment,
    CheckError, CheckedProject, CommandLineSettings, CompiledComponentStorage, ConfigurationChoice,
    ConfigurationLoadError, InMemoryFileSystem, InMemoryRemoteRepositoryFiles,
    NamedReferenceFreshness, NetworkAccess, PluginLimits, PluginRuntime, PluginSupport,
    RemoteFileCachePolicy, RemoteFindingVisibility, RemoteRepositoryFiles, SettingOrigin,
    SettingValue, check_paths_with_configuration, check_paths_with_configuration_until_cancelled,
    configuration_choice_with_variable, effective_settings, load_configuration,
};
use actionlint_host_interfaces::{
    GitError, GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing, RemoteFileLocation,
    RemoteRepository, RemoteRepositoryHost, RemoteRevision,
};

struct OutsideGit;

impl GitRepository for OutsideGit {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    }
}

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
        git: &OutsideGit,
        platform_cache_directory,
        remote_files,
        plugins: PluginSupport::RunComponents(PluginRuntime::new(
            PluginLimits::default(),
            CompiledComponentStorage::ProcessMemory,
        )),
        repository_file_scope: RepositoryFileScope::WholeRepository,
    }
}

fn check(
    file_system: &InMemoryFileSystem,
    command_line: &CommandLineSettings,
) -> Result<Vec<CheckedProject>, CheckError> {
    check_paths_with_configuration(
        &environment(
            file_system,
            &no_remote_files,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from("repo")],
        command_line,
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

fn messages(checked: &[CheckedProject]) -> Vec<String> {
    checked
        .iter()
        .flat_map(|checked| &checked.analysis.diagnostics)
        .map(|diagnostic| diagnostic.message().to_owned())
        .collect()
}

fn wordings(checked: &[CheckedProject]) -> Vec<(String, Option<String>)> {
    checked
        .iter()
        .flat_map(|checked| &checked.analysis.diagnostics)
        .map(|diagnostic| {
            (
                diagnostic.message().to_owned(),
                diagnostic.help().map(str::to_owned),
            )
        })
        .collect()
}

#[test]
fn the_project_configuration_sets_levels_selects_files_and_ignores_findings() {
    let checked = check(&repository(CONFIGURATION), &CommandLineSettings::default()).unwrap();
    assert_eq!(checked[0].project.documents().len(), 1);
    assert_eq!(
        findings(&checked),
        [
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
        ]
    );
    assert_eq!(
        wordings(&checked)[2],
        (
            "ignore of job-id for job \"never\" matches no diagnostic".to_owned(),
            Some("remove it".to_owned())
        )
    );
    let messages = messages(&checked);
    assert_eq!(
        messages[3],
        "setting \"mystery\" is not a configuration setting"
    );
    assert!(checked[0].analysis.completeness.is_complete());
}

#[test]
fn unsupported_settings_make_the_analysis_incomplete_and_withhold_unused_ignores() {
    let configuration = formatdoc!(
        r#"
        {CONFIGURATION}extends:
          - base.yml
    "#
    );
    let checked = check(&repository(&configuration), &CommandLineSettings::default()).unwrap();
    assert!(
        !findings(&checked)
            .iter()
            .any(|(_, rule, _, _)| rule == "unused-suppression")
    );
    assert_eq!(
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        [
            "setting \"extends\" belongs to the Go configuration format and has no implementation here, so the check ignores it"
        ]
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
        &CommandLineSettings::default(),
    )
    .unwrap();
    assert_eq!(
        findings(&checked)
            .into_iter()
            .filter(|(file, _, _, _)| file == CONFIGURATION_FILE)
            .collect::<Vec<_>>(),
        [finding(
            CONFIGURATION_FILE,
            "configuration",
            "invalid-configuration-value",
            Severity::Error
        )]
    );
    assert!(messages(&checked).contains(
        &"setting \"lint.rules.preset\" is \"most\", and it must be one of \"recommended\", \"all\", \"none\"".to_owned()
    ));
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
        &CommandLineSettings {
            configuration: ConfigurationChoice::NoConfiguration,
            ..CommandLineSettings::default()
        },
    )
    .unwrap();
    assert_eq!(checked[0].project.documents().len(), 2);
    assert!(findings(&checked).contains(&finding(
        CI,
        "deprecated-commands",
        "deprecated-workflow-command",
        Severity::Error
    )));
    let checked = check(
        &file_system,
        &CommandLineSettings {
            configuration: ConfigurationChoice::UseFile(PathBuf::from("other.toml")),
            ..CommandLineSettings::default()
        },
    )
    .unwrap();
    assert_eq!(findings(&checked), []);
}

#[test]
fn configuration_files_that_cannot_be_loaded_stop_the_check() {
    let directory = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", WORKFLOW)
        .with_file("repo/.github/actionlint.yaml/inside", "");
    assert!(matches!(
        check(&directory, &CommandLineSettings::default()),
        Err(CheckError::Configuration(ConfigurationLoadError::NotAFile(path))) if path == Path::new("repo/.github/actionlint.yaml")
    ));
    let unknown_format = CommandLineSettings {
        configuration: ConfigurationChoice::UseFile(PathBuf::from("settings.ini")),
        ..CommandLineSettings::default()
    };
    assert!(matches!(
        check(&repository(CONFIGURATION), &unknown_format),
        Err(CheckError::Configuration(
            ConfigurationLoadError::UnknownFormat(_)
        ))
    ));
    let missing = CommandLineSettings {
        configuration: ConfigurationChoice::UseFile(PathBuf::from("missing.toml")),
        ..CommandLineSettings::default()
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
    assert_eq!(
        ConfigurationLoadError::NotAFile(PathBuf::from("a")).to_string(),
        "a: the configuration file is not a regular file"
    );
    assert_eq!(
        ConfigurationLoadError::UnknownFormat(PathBuf::from("a.ini")).to_string(),
        "a.ini: the configuration file name ends in none of .yaml, .yml, .json, .jsonc and .toml"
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
        &CommandLineSettings::default(),
        Some(PathBuf::from("platform-cache")),
    )
    .unwrap();
    assert_eq!(from_file.network_access.value, NetworkAccess::Offline);
    assert!(matches!(
        from_file.network_access.origin,
        SettingOrigin::ConfigurationFile { .. }
    ));
    assert_eq!(
        from_file.cache_directory.value,
        Some(PathBuf::from("repo/.cache/actionlint"))
    );
    assert_eq!(
        from_file.named_reference_freshness.value,
        Duration::from_secs(7200)
    );
    assert_eq!(
        from_file.remote_file_cache_policy(),
        RemoteFileCachePolicy {
            network_access: NetworkAccess::Offline,
            named_reference_freshness: NamedReferenceFreshness::RefetchAfter(Duration::from_secs(
                7200
            )),
        }
    );
    assert_eq!(
        from_file
            .plugin_components
            .iter()
            .map(|plugin| plugin.value.clone())
            .collect::<Vec<_>>(),
        [PathBuf::from("repo/plugins/example.wasm")]
    );
    assert_eq!(
        from_file.remote_findings.value,
        RemoteFindingVisibility::EveryFinding
    );
    assert_eq!(
        from_file.origin_label(from_file.remote_findings.origin),
        "repo/.github/actionlint.yaml:6:20"
    );
    let loaded = from_file.configuration.as_ref().unwrap();
    assert_eq!(
        from_file.origin_label(from_file.network_access.origin),
        "repo/.github/actionlint.yaml:2:12"
    );
    assert_eq!(
        loaded.origin_label(SettingOrigin::BuiltInDefault),
        "default"
    );
    let from_flags = effective_settings(
        &file_system,
        root,
        &CommandLineSettings {
            configuration: ConfigurationChoice::DiscoverInProjectRoot,
            network_access: Some(NetworkAccess::Online),
            cache_directory: Some(PathBuf::from("flag-cache")),
            plugin_components: vec![PathBuf::from("flag.wasm")],
            remote_findings: Some(RemoteFindingVisibility::OnlyFindingsThatFailTheRun),
        },
        Some(PathBuf::from("platform-cache")),
    )
    .unwrap();
    assert_eq!(
        from_flags.remote_findings,
        SettingValue {
            value: RemoteFindingVisibility::OnlyFindingsThatFailTheRun,
            origin: SettingOrigin::CommandLine,
        }
    );
    assert_eq!(from_flags.network_access.value, NetworkAccess::Online);
    assert_eq!(from_flags.network_access.origin, SettingOrigin::CommandLine);
    assert_eq!(
        from_flags.origin_label(from_flags.network_access.origin),
        "command line"
    );
    assert_eq!(
        from_flags.cache_directory.value,
        Some(PathBuf::from("flag-cache"))
    );
    assert_eq!(
        from_flags
            .plugin_components
            .iter()
            .map(|plugin| (
                plugin.value.clone(),
                plugin.origin == SettingOrigin::CommandLine
            ))
            .collect::<Vec<_>>(),
        [
            (PathBuf::from("repo/plugins/example.wasm"), false),
            (PathBuf::from("flag.wasm"), true)
        ]
    );
    let defaults = effective_settings(
        &InMemoryFileSystem::new().with_file("repo/.git/HEAD", ""),
        root,
        &CommandLineSettings::default(),
        Some(PathBuf::from("platform-cache")),
    )
    .unwrap();
    assert!(defaults.configuration.is_none());
    assert_eq!(
        defaults.remote_findings,
        SettingValue {
            value: RemoteFindingVisibility::OnlyFindingsThatFailTheRun,
            origin: SettingOrigin::BuiltInDefault,
        }
    );
    assert_eq!(defaults.network_access.value, NetworkAccess::Online);
    assert_eq!(
        defaults.network_access.origin,
        SettingOrigin::BuiltInDefault
    );
    assert_eq!(
        defaults.origin_label(defaults.network_access.origin),
        "default"
    );
    assert_eq!(
        defaults.cache_directory.value,
        Some(PathBuf::from("platform-cache"))
    );
    assert_eq!(
        defaults.named_reference_freshness.value,
        Duration::from_secs(86_400)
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
    let online =
        effective_settings(&online_file, root, &CommandLineSettings::default(), None).unwrap();
    assert_eq!(online.network_access.value, NetworkAccess::Online);
    assert_eq!(online.cache_directory.value, None);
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
    check_paths_with_configuration(
        &environment(
            &file_system,
            &recording,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from("repo")],
        &CommandLineSettings::default(),
    )
    .unwrap();
    check_paths_with_configuration(
        &environment(
            &file_system,
            &recording,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from("repo")],
        &CommandLineSettings {
            network_access: Some(NetworkAccess::Online),
            cache_directory: Some(PathBuf::from("flag-cache")),
            ..CommandLineSettings::default()
        },
    )
    .unwrap();
    let calls = calls.into_inner();
    assert_eq!(
        calls
            .iter()
            .map(|(policy, directory)| (policy.network_access, directory.clone()))
            .collect::<Vec<_>>(),
        [
            (NetworkAccess::Offline, PathBuf::from("platform-cache")),
            (NetworkAccess::Online, PathBuf::from("flag-cache")),
        ]
    );
    let no_cache = check_paths_with_configuration(
        &environment(&file_system, &no_remote_files, None),
        &[PathBuf::from("repo")],
        &CommandLineSettings::default(),
    );
    assert!(matches!(no_cache, Err(CheckError::NoCacheDirectory)));
    assert_eq!(
        CheckError::NoCacheDirectory.to_string(),
        "the platform has no cache directory"
    );
    assert_eq!(
        CheckError::NoCacheDirectory.help(),
        Some("pass --cache-directory or set network.cache-directory")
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
    let checked = check_paths_with_configuration(
        &environment(&file_system, &no_remote_files, Some(PathBuf::from("cache"))),
        &[PathBuf::from("skipped.yml")],
        &CommandLineSettings::default(),
    )
    .unwrap();
    assert_eq!(
        findings(&checked),
        [finding(
            "skipped.yml",
            "shell-name",
            "unknown-shell-name",
            Severity::Warning
        )]
    );
}

fn runner_findings(configuration: &str, runs_on: &str) -> Vec<Finding> {
    let workflow = formatdoc!(
        r#"
            on: push
            permissions: {{}}
            jobs:
              build:
                runs-on: {runs_on}
                steps:
                  - run: echo
        "#
    );
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", &workflow)
        .with_file("repo/.github/actionlint.yaml", configuration);
    findings(&check(&file_system, &CommandLineSettings::default()).unwrap())
}

/// Ported from `TestUnavailableRunnerLabelsDoNotBecomeAnEmptyAllowlist` in the Go implementation.
///
/// - [`repository_facts_test.go`, line 139][go-test]
///
/// [go-test]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/repository_facts_test.go#L139
#[test]
fn repository_runners_declare_the_labels_beyond_the_hosted_ones() {
    let unknown = finding(CI, "runner-label", "unknown-runner-label", Severity::Error);
    for (configuration, runs_on, expected) in [
        ("{}", "private-pool", vec![]),
        ("repository: {runners: null}", "private-pool", vec![]),
        (
            "repository: {runners: []}",
            "private-pool",
            vec![unknown.clone()],
        ),
        (
            "repository: {runners: [private-pool]}",
            "private-pool",
            vec![],
        ),
        (
            "repository: {runners: []}",
            "[self-hosted, Linux, ARM64, ubuntu-latest]",
            vec![],
        ),
        (
            "repository: {runners: ['gpu-*']}",
            "[self-hosted, gpu-a100]",
            vec![],
        ),
        (
            "repository: {runners: ['gpu-*']}",
            "[self-hosted, cpu-a100]",
            vec![unknown.clone()],
        ),
        ("repository: {runners: []}", "${{ vars.RUNNER }}", vec![]),
        (
            "repository: {runners: []}",
            "{group: runners, labels: [private-pool]}",
            vec![unknown.clone()],
        ),
    ] {
        assert_eq!(
            runner_findings(configuration, runs_on),
            expected,
            "{configuration} {runs_on}"
        );
    }
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: private-pool
                    steps:
                      - run: echo
            "#},
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            "repository: {runners: []}\n",
        );
    assert_eq!(
        wordings(&check(&file_system, &CommandLineSettings::default()).unwrap()),
        [(
            "runner label \"private-pool\" is neither a GitHub-hosted label nor a self-hosted label, and no pattern in repository.runners matches it".to_owned(),
            Some("fix the label, or add it to repository.runners".to_owned())
        )]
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
                      - run: echo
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
    let checked = check(&file_system, &CommandLineSettings::default()).unwrap();
    assert_eq!(
        findings(&checked),
        [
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
        ]
    );
    assert_eq!(
        messages(&checked),
        [
            "setting \"repository.runners[0]\" holds the invalid runner label pattern \"gpu-[\": a character class opened with [ has no closing ]",
            "setting \"repository.mystery\" is not a configuration setting",
        ]
    );
    assert_eq!(
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        [
            "rules invalid-output-file and shellcheck cannot check the run scripts without a shell on runners of unknown platform in repo/.github/workflows/ci.yml",
        ]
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
    let checked = check(&file_system, &CommandLineSettings::default()).unwrap();
    let ci_findings: Vec<Finding> = findings(&checked)
        .into_iter()
        .filter(|(file, _, _, _)| file == CI)
        .collect();
    assert_eq!(
        ci_findings,
        [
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
        ]
    );
    let wordings = wordings(&checked);
    assert!(
        wordings.contains(&(
            "local-actions maps \"./mapped-missing\" to directory \"nowhere\", which has no action.yml, action.yaml or Dockerfile in this repository".to_owned(),
            Some("map it to the checked-in directory that holds the action.yml".to_owned())
        )),
        "{wordings:?}"
    );
    assert_eq!(
        checked[0].project.local_action_source("generated"),
        Some("actions/source")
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
    let checked = check(&file_system, &CommandLineSettings::default()).unwrap();
    let configuration_wordings: Vec<(&str, Option<&str>)> = checked[0]
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "configuration")
        .map(|diagnostic| (diagnostic.message(), diagnostic.help()))
        .collect();
    assert_eq!(
        configuration_wordings,
        [
            (
                "setting \"local-actions.generated\" names the action directory \"generated\", and it must start with ./ or $/",
                None
            ),
            (
                "setting \"local-actions../up\" names the action directory \"./a/../../b\", and it leads outside the repository",
                None
            ),
            (
                "setting \"local-actions../x\" names the action directory \"./${{ inputs.dir }}\", and it must be a literal repository path without a backslash, a colon, a control character or ${{",
                None
            ),
            (
                "setting \"local-actions.$/same\" maps the action directory \"./same\" a second time",
                Some("keep one mapping")
            ),
            (
                "setting \"local-actions../number\" is a number, and it must be a string",
                None
            ),
        ]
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
    assert_eq!(
        configuration_name(&nested, "outer/inner/src"),
        Some("outer/inner/.github/actionlint.toml".to_owned())
    );
    assert_eq!(
        configuration_name(&nested, "outer/inner/deep"),
        Some("outer/inner/deep/.github/actionlint.yaml".to_owned())
    );
    assert_eq!(
        configuration_name(&nested, "outer/plain"),
        Some("outer/plain/.github/actionlint.yaml".to_owned())
    );
    assert_eq!(
        configuration_name(&nested, "outer"),
        Some("outer/.github/actionlint.yaml".to_owned())
    );
    let outside = InMemoryFileSystem::new()
        .with_file("loose/.github/actionlint.yaml", "{}\n")
        .with_file("loose/deep/workflow.yml", "on: push\n")
        .with_file("bare/actionlint.yaml", "{}\n");
    assert_eq!(
        configuration_name(&outside, "loose/deep"),
        Some("loose/.github/actionlint.yaml".to_owned())
    );
    assert_eq!(configuration_name(&outside, "bare"), None);
}

/// `ACTIONLINT_CONFIG` acts like `--config` only without a flag.
///
/// - [`config.md`, lines 19 and 20][configuration-variable]
///
/// [configuration-variable]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L19-L20
#[test]
fn the_configuration_variable_replaces_discovery_only() {
    assert_eq!(CONFIGURATION_VARIABLE, "ACTIONLINT_CONFIG");
    assert_eq!(
        configuration_choice_with_variable(
            ConfigurationChoice::DiscoverInProjectRoot,
            Some("ci/actionlint.toml")
        ),
        ConfigurationChoice::UseFile(PathBuf::from("ci/actionlint.toml"))
    );
    assert_eq!(
        configuration_choice_with_variable(ConfigurationChoice::DiscoverInProjectRoot, Some("")),
        ConfigurationChoice::DiscoverInProjectRoot
    );
    assert_eq!(
        configuration_choice_with_variable(ConfigurationChoice::DiscoverInProjectRoot, None),
        ConfigurationChoice::DiscoverInProjectRoot
    );
    assert_eq!(
        configuration_choice_with_variable(
            ConfigurationChoice::UseFile(PathBuf::from("flag.toml")),
            Some("ci/actionlint.toml")
        ),
        ConfigurationChoice::UseFile(PathBuf::from("flag.toml"))
    );
    assert_eq!(
        configuration_choice_with_variable(
            ConfigurationChoice::NoConfiguration,
            Some("ci/actionlint.toml")
        ),
        ConfigurationChoice::NoConfiguration
    );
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
    let settings = CommandLineSettings::default();
    let requester = AnalysisCancellationRequester::new();
    let checked = check_paths_with_configuration_until_cancelled(
        &environment,
        &paths,
        &settings,
        &requester.cancellation(),
    );
    assert!(
        checked
            .as_ref()
            .is_ok_and(|checked| !findings(checked).is_empty())
    );
    assert_eq!(
        checked,
        check_paths_with_configuration(&environment, &paths, &settings)
    );
    requester.request_cancellation();
    assert_eq!(
        check_paths_with_configuration_until_cancelled(
            &environment,
            &paths,
            &settings,
            &requester.cancellation(),
        ),
        Err(CheckError::Cancelled(AnalysisCancelled))
    );
    assert_eq!(
        CheckError::Cancelled(AnalysisCancelled).to_string(),
        "the analysis stopped on a cancellation request"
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

fn step_name_required_plugin_component() -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("../wasm32-wasip2/release/actionlint_example_step_name_required_plugin.wasm");
    assert!(
        path.is_file(),
        "{}: `mise run plugins:examples` builds the example plugin components",
        path.display()
    );
    path
}

#[test]
fn every_remote_finding_with_plugins_notes_once_that_plugin_rules_skip_remote_documents() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", REMOTE_ACTION_WORKFLOW);
    let reasons = |remote_findings: Option<RemoteFindingVisibility>| {
        let checked = check_paths_with_configuration(
            &environment(
                &file_system,
                &remote_action_files,
                Some(PathBuf::from("platform-cache")),
            ),
            &[PathBuf::from("repo")],
            &CommandLineSettings {
                plugin_components: vec![step_name_required_plugin_component()],
                remote_findings,
                ..CommandLineSettings::default()
            },
        )
        .unwrap();
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness()
            .to_vec()
    };
    assert_eq!(
        reasons(Some(RemoteFindingVisibility::EveryFinding)),
        [
            "plugin rules run on the project files only, and report nothing in remote actions and reusable workflows"
        ]
    );
    assert_eq!(reasons(None), Vec::<String>::new());
}

fn fixture_findings(workflow: &str, configuration: &str) -> Vec<Finding> {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", workflow)
        .with_file("repo/.github/actionlint.yaml", configuration);
    findings(&check(&file_system, &CommandLineSettings::default()).unwrap())
}

fn fixture_wordings(workflow: &str, configuration: &str) -> Vec<(String, Option<String>)> {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", workflow)
        .with_file("repo/.github/actionlint.yaml", configuration);
    wordings(&check(&file_system, &CommandLineSettings::default()).unwrap())
}

#[test]
fn the_go_fixtures_for_repository_variables_and_secrets_report_each_unlisted_name() {
    let variable = finding(
        CI,
        "expression-reference",
        "unknown-configuration-variable",
        Severity::Error,
    );
    let secret = finding(
        CI,
        "expression-reference",
        "unknown-secret",
        Severity::Error,
    );
    for (workflow, configuration, expected) in [
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-config-variable-empty-list.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-config-variable-empty-list.config.yml"
            ),
            variable.clone(),
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-config-variable-undefined.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-config-variable-undefined.config.yml"
            ),
            variable.clone(),
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-secret-empty-list.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-secret-empty-list.config.yml"
            ),
            secret.clone(),
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-secret-undefined.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-secret-undefined.config.yml"
            ),
            secret.clone(),
        ),
    ] {
        assert_eq!(
            fixture_findings(workflow, configuration),
            [expected],
            "{configuration}"
        );
    }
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

#[test]
fn unlisted_variables_and_secrets_name_the_list_in_the_statement() {
    assert_eq!(
        fixture_wordings(
            VARIABLE_AND_SECRET_WORKFLOW,
            "repository: {variables: {}, secrets: []}\n",
        ),
        [
            (
                "configuration variable \"BAR\" is not in repository.variables, which lists no variable".to_owned(),
                Some("add BAR to repository.variables in the configuration file".to_owned()),
            ),
            (
                "secret \"BAR\" is not in repository.secrets, which lists no secret".to_owned(),
                Some("add BAR to repository.secrets in the configuration file".to_owned()),
            ),
        ]
    );
    assert_eq!(
        fixture_wordings(
            VARIABLE_AND_SECRET_WORKFLOW,
            "repository: {variables: {FOO: null, BAZ: x}, secrets: [FOO, BAZ]}\n",
        ),
        [
            (
                "configuration variable \"BAR\" is not in repository.variables, which lists \"BAZ\", \"FOO\"".to_owned(),
                Some("fix the name, or add BAR to repository.variables in the configuration file".to_owned()),
            ),
            (
                "secret \"BAR\" is not in repository.secrets, which lists \"BAZ\", \"FOO\"".to_owned(),
                Some("fix the name, or add BAR to repository.secrets in the configuration file".to_owned()),
            ),
        ]
    );
}

#[test]
fn listed_builtin_declared_and_environment_names_are_not_reported() {
    let reported = |workflow: &str, configuration: &str| -> Vec<String> {
        fixture_findings(workflow, configuration)
            .into_iter()
            .filter(|(_, rule, _, _)| rule == "expression-reference")
            .map(|(_, rule, code, _)| format!("{rule}/{code}"))
            .collect()
    };
    let empty_lists = "repository: {variables: {}, secrets: []}\n";
    assert_eq!(
        reported(VARIABLE_AND_SECRET_WORKFLOW, "{}\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        reported(
            VARIABLE_AND_SECRET_WORKFLOW,
            "repository: {variables: {bar: null}, secrets: [bar]}\n",
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        reported(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
                        env:
                          A: ${{ vars['BAR'] }}
                          B: ${{ secrets['BAR'] }}
            "#},
            empty_lists,
        ),
        [
            "expression-reference/unknown-configuration-variable",
            "expression-reference/unknown-secret",
        ]
    );
    assert_eq!(
        reported(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
                        env:
                          A: ${{ vars[env.NAME] }}
                          B: ${{ vars.BAR + }}
            "#},
            empty_lists,
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        reported(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/callee.yml
                    secrets:
                      TOKEN: ${{ secrets.BAR }}
            "#},
            empty_lists,
        ),
        ["expression-reference/unknown-secret"]
    );
    assert_eq!(
        reported(
            indoc! {r#"
                on:
                  workflow_call:
                    secrets:
                      DEPLOY_KEY:
                        required: true
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
                        env:
                          A: ${{ secrets.GITHUB_TOKEN }}
                          B: ${{ secrets.deploy_key }}
            "#},
            empty_lists,
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        reported(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  deploy:
                    runs-on: ubuntu-latest
                    environment: production
                    steps:
                      - run: echo
                        env:
                          A: ${{ vars.BAR }}
                          B: ${{ secrets.BAR }}
            "#},
            empty_lists,
        ),
        Vec::<String>::new()
    );
}

#[test]
fn unlisted_names_in_a_deployment_environment_job_leave_a_note() {
    let reasons = |configuration: &str| -> Vec<String> {
        let file_system = InMemoryFileSystem::new()
            .with_file("repo/.git/HEAD", "")
            .with_file(
                "repo/.github/workflows/ci.yml",
                indoc! {r#"
                    on: push
                    permissions: {}
                    jobs:
                      deploy:
                        runs-on: ubuntu-latest
                        environment: production
                        steps:
                          - run: echo
                            env:
                              A: ${{ vars.BAR }}
                "#},
            )
            .with_file("repo/.github/actionlint.yaml", configuration);
        check(&file_system, &CommandLineSettings::default()).unwrap()[0]
            .analysis
            .completeness
            .reasons_for_incompleteness()
            .to_vec()
    };
    assert_eq!(
        reasons("repository: {variables: {}}\n"),
        [
            "rule expression-reference cannot check the vars and secrets names of a job with a deployment environment, whose own variables and secrets the configuration does not list in repo/.github/workflows/ci.yml"
        ]
    );
    assert_eq!(
        reasons("repository: {variables: {BAR: null}}\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_composite_action_reports_only_that_its_variables_are_unavailable() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - run: echo
                      shell: bash
                      env:
                        A: ${{ vars.BAR }}
            "#},
        )
        .with_file(
            "repo/.github/actionlint.yaml",
            "repository: {variables: {FOO: null}}\n",
        );
    assert_eq!(
        findings(&check(&file_system, &CommandLineSettings::default()).unwrap()),
        [finding(
            "repo/action.yml",
            "context-availability",
            "unavailable-context",
            Severity::Error
        )]
    );
}

#[test]
fn invalid_repository_variables_and_secrets_are_configuration_errors() {
    assert_eq!(
        fixture_wordings(
            VARIABLE_AND_SECRET_WORKFLOW,
            "repository: {variables: {BAR: 1}, secrets: {BAR: x}}\n",
        ),
        [
            (
                "secret \"BAR\" is not in repository.secrets, which lists no secret".to_owned(),
                Some("add BAR to repository.secrets in the configuration file".to_owned()),
            ),
            (
                "setting \"repository.variables.BAR\" is a number, and it must be a string or null"
                    .to_owned(),
                None,
            ),
            (
                "setting \"repository.secrets\" is a mapping, and it must be a list".to_owned(),
                None,
            ),
        ]
    );
    assert_eq!(
        fixture_wordings(
            VARIABLE_AND_SECRET_WORKFLOW,
            "repository: {variables: null, secrets: null}\n",
        ),
        []
    );
}

#[test]
fn the_go_fixtures_for_job_timeout_bounds_report_the_timeout_outside_them() {
    for (workflow, configuration, code) in [
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/job-timeout/timeout-above-maximum.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/job-timeout/timeout-above-maximum.config.yml"
            ),
            "timeout-above-configured-maximum",
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/job-timeout/timeout-below-minimum.yml"
            ),
            include_str!(
                "../../../../tests/fixtures/go-codes/job-timeout/timeout-below-minimum.config.yml"
            ),
            "timeout-below-configured-minimum",
        ),
    ] {
        assert_eq!(
            fixture_findings(workflow, configuration),
            [finding(CI, "job-timeout", code, Severity::Error)],
            "{configuration}"
        );
    }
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
fn job_timeout_bounds_report_literal_timeouts_outside_them() {
    assert_eq!(
        fixture_wordings(
            TIMEOUT_WORKFLOW,
            indoc! {r#"
                lint:
                  rules:
                    disable: [shellcheck]
                    conventions:
                      forbidden-suppression:
                        level: on
                        options: { report: suppression }
                      job-timeout:
                        level: on
                        options: { min-minutes: 5, max-minutes: 60 }
            "#},
        ),
        [
            (
                "job \"short\" sets timeout-minutes to 1, below the configured min-minutes of 5"
                    .to_owned(),
                Some("raise timeout-minutes to at least 5".to_owned()),
            ),
            (
                "job \"long\" sets timeout-minutes to 120, above the configured max-minutes of 60"
                    .to_owned(),
                Some("lower timeout-minutes to at most 60".to_owned()),
            ),
        ]
    );
}

#[test]
fn invalid_job_timeout_bounds_are_configuration_errors() {
    let wordings_of = |options: &str| -> Vec<String> {
        fixture_wordings(
            TIMEOUT_WORKFLOW,
            &formatdoc!(
                r#"
                    lint:
                      rules:
                        disable: [shellcheck]
                        conventions:
                          job-timeout:
                            level: on
                            options: {options}
                "#
            ),
        )
        .into_iter()
        .map(|(statement, _)| statement)
        .collect()
    };
    assert_eq!(
        wordings_of("{ min-minutes: 0 }"),
        [
            "setting \"lint.rules.conventions.job-timeout.options.min-minutes\" is \"0\", and it must be a finite number of minutes above zero"
        ]
    );
    assert_eq!(
        wordings_of("{ max-minutes: .inf }"),
        [
            "setting \"lint.rules.conventions.job-timeout.options.max-minutes\" is \".inf\", and it must be a finite number of minutes above zero"
        ]
    );
    assert_eq!(
        wordings_of("{ max-minutes: soon }"),
        [
            "setting \"lint.rules.conventions.job-timeout.options.max-minutes\" is a string, and it must be a number"
        ]
    );
    assert_eq!(
        wordings_of("{ min-minutes: 90, max-minutes: 60 }"),
        [
            "setting \"lint.rules.conventions.job-timeout.options.min-minutes\" is 90, above max-minutes 60, so no timeout can satisfy both"
        ]
    );
    assert_eq!(
        wordings_of("5"),
        [
            "setting \"lint.rules.conventions.job-timeout.options\" is a number, and it must be a mapping"
        ]
    );
    assert_eq!(
        wordings_of("{ minutes: 5 }"),
        [
            "setting \"lint.rules.conventions.job-timeout.options.minutes\" is not a configuration setting"
        ]
    );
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
        assert_eq!(
            of_rule(configuration),
            [finding(CI, rule, code, Severity::Warning)],
            "{rule}"
        );
        let without_the_rule = indoc! {r#"
            lint:
              rules:
                disable: [shellcheck]
        "#};
        assert_eq!(of_rule(without_the_rule), [], "{rule}");
    }
}
