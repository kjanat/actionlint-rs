use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use actionlint::diagnostic::Severity;
use actionlint::{
    CheckEnvironment, CheckError, CheckedProject, CommandLineSettings, ConfigurationChoice,
    ConfigurationLoadError, InMemoryFileSystem, InMemoryRemoteRepositoryFiles,
    NamedReferenceFreshness, NetworkAccess, PluginLimits, RemoteFileCachePolicy,
    RemoteRepositoryFiles, SettingOrigin, check_paths_with_configuration, effective_settings,
};
use actionlint_host_interfaces::{GitError, GitRepository, GitWorkingTreeListing};

struct OutsideGit;

impl GitRepository for OutsideGit {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }
}

const WORKFLOW: &str = "on: push
permissions: {}
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: echo \"::set-output name=a::b\"
      - run: echo ${{ join('x', ',') }}
      - run: \"\"
";

const SKIPPED_WORKFLOW: &str = "on: push
permissions: {}
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: echo
        shell: fish
";

const CONFIGURATION: &str = "lint:
  rules:
    correctness:
      deprecated-commands: warn
      join-literal: on
    disable: [cron-schedule]
mystery: 1
files:
  excludes: [\".github/workflows/skipped.yml\"]
ignores:
  - rule: empty-run
    file: .github/workflows/ci.yml
  - rule: job-id
    job: never
";

fn repository(configuration: &str) -> InMemoryFileSystem {
    InMemoryFileSystem::new()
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
        plugin_limits: PluginLimits::default(),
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
    let messages = messages(&checked);
    assert_eq!(
        messages[2],
        "ignore of job-id for job \"never\" matches no diagnostic; remove it"
    );
    assert_eq!(
        messages[3],
        "setting \"mystery\" is not a configuration setting"
    );
    assert!(checked[0].analysis.completeness.is_complete());
}

#[test]
fn unsupported_settings_make_the_analysis_incomplete_and_withhold_unused_ignores() {
    let configuration = format!("{CONFIGURATION}local-actions:\n  ./a: ./b\n");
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
            "setting \"local-actions\" belongs to the Go configuration format and has no implementation here, so the check ignores it"
        ]
    );
}

#[test]
fn invalid_configuration_values_are_error_diagnostics_in_the_configuration_file() {
    let checked = check(
        &repository("lint:\n  rules:\n    preset: most\n"),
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
    let file_system =
        repository(CONFIGURATION).with_file("other.toml", "[lint.rules]\npreset = \"none\"\n");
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

const NETWORK: &str = "network:\n  offline: true\n  cache-directory: .cache/actionlint\n  refetch-named-references-after: 2h\nplugins:\n  - name: example\n    component: plugins/example.wasm\n";

#[test]
fn flags_override_the_configuration_file_and_the_file_overrides_the_defaults() {
    let file_system = InMemoryFileSystem::new().with_file("repo/.github/actionlint.yaml", NETWORK);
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
        },
        Some(PathBuf::from("platform-cache")),
    )
    .unwrap();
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
        &InMemoryFileSystem::new(),
        root,
        &CommandLineSettings::default(),
        Some(PathBuf::from("platform-cache")),
    )
    .unwrap();
    assert!(defaults.configuration.is_none());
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
    let online_file = InMemoryFileSystem::new().with_file(
        "repo/.github/actionlint.yaml",
        "network:\n  offline: false\n",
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
    let file_system = repository("network:\n  offline: true\n");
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
        "the platform has no cache directory; pass --cache-directory or set network.cache-directory"
    );
}

#[test]
fn named_files_are_checked_with_the_configuration_of_the_current_directory_even_when_excluded() {
    let file_system = InMemoryFileSystem::new()
        .with_file(".github/actionlint.yaml", "files:\n  excludes: [\"**\"]\nlint:\n  rules:\n    correctness:\n      shell-name: warn\n")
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
