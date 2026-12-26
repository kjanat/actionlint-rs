use indoc::formatdoc;
use indoc::indoc;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckError;
use actionlint::CheckVerdict;
use actionlint::CheckedProject;
use actionlint::ConfiguredPlugin;
use actionlint::check_paths;
use actionlint::check_paths_with_plugins;
use actionlint::check_verdict;
use actionlint::load_plugins;
use actionlint_compiled_plugin_components_for_tests::host_protocol_probe_plugin_component;
use actionlint_diagnostic::Blocking;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::RuleNamespace;
use actionlint_native_host_implementations::clock::SystemClock;
use actionlint_native_host_implementations::remote_file_disk_cache::CachedRemoteRepositoryFiles;
use actionlint_plugin_host::CompiledComponentStorage;
use actionlint_plugin_host::PluginLimits;
use actionlint_plugin_host::WasmtimeRuleProviderLoader;
use actionlint_project_model::host_ports::CommitId;
use actionlint_project_model::host_ports::CommittedFileLocation;
use actionlint_project_model::host_ports::DEFAULT_NAMED_REFERENCE_FRESHNESS;
use actionlint_project_model::host_ports::DirectoryEntry;
use actionlint_project_model::host_ports::DirectoryEntryKind;
use actionlint_project_model::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_model::host_ports::FileSystem;
use actionlint_project_model::host_ports::FileSystemError;
use actionlint_project_model::host_ports::FileSystemFailure;
use actionlint_project_model::host_ports::GitError;
use actionlint_project_model::host_ports::GitFileMode;
use actionlint_project_model::host_ports::GitIgnoreFileMatches;
use actionlint_project_model::host_ports::GitListedFile;
use actionlint_project_model::host_ports::GitRecordedMode;
use actionlint_project_model::host_ports::GitRepository;
use actionlint_project_model::host_ports::GitWorkingTreeListing;
use actionlint_project_model::host_ports::NetworkAccess;
use actionlint_project_model::host_ports::RemoteCommit;
use actionlint_project_model::host_ports::RemoteFileCachePolicy;
use actionlint_project_model::host_ports::RemoteFileLocation;
use actionlint_project_model::host_ports::RemoteRepository;
use actionlint_project_model::host_ports::RemoteRepositoryHost;
use actionlint_project_model::host_ports::RemoteRevision;
use actionlint_project_model::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_model::hosts_without_effects::InMemoryRemoteRepositoryFiles;
use actionlint_project_model::hosts_without_effects::NoGitRepository;
use actionlint_project_model::loading::DiscoveryError;
use actionlint_project_model::loading::ResolutionError;
use actionlint_rule_analysis::external_rule_providers::PluginCallFailure;
use actionlint_rule_analysis::external_rule_providers::PluginFailure;
use actionlint_rule_analysis::external_rule_providers::PluginFailureCause;
use actionlint_rule_analysis::rule_declarations::InvalidRuleDeclaration;
use std::collections::BTreeSet;

#[path = "../shared_support/located_text.rs"]
mod located_text;

use located_text::TextBeforeOnTheLineAndTextUnderTheSpan;
use located_text::rules_and_located_texts_of_each_incompleteness_note;
use located_text::text_before_on_the_line_and_text_under_the_span;

const WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
          - uses: ./actions/setup
            with:
              undeclared: value
          - run: echo
            shell: fish
"#};

const MANIFEST: &str = indoc! {r#"
    name: setup
    description: Sets up
    runs:
      using: composite
      steps:
        - run: echo
          shell: bash
"#};

fn repository() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", WORKFLOW)
        .with_file("repo/actions/setup/action.yml", MANIFEST)
        .with_file("loose.yml", WORKFLOW)
        .with_file("actions/setup/action.yml", MANIFEST)
}

fn findings(checked: &[CheckedProject]) -> Vec<(String, String, String)> {
    checked
        .iter()
        .flat_map(|checked| {
            checked.analysis.diagnostics.iter().map(|diagnostic| {
                (
                    checked
                        .project
                        .source(diagnostic.origin().source)
                        .unwrap()
                        .name()
                        .to_owned(),
                    diagnostic.rule().to_string(),
                    diagnostic.code().to_string(),
                )
            })
        })
        .collect()
}

fn finding(file: &str, rule: &str, code: &str) -> (String, String, String) {
    (file.to_owned(), rule.to_owned(), code.to_owned())
}

#[test]
fn directories_and_named_files_run_through_discovery_resolution_and_analysis() {
    let checked = check_paths(
        &repository(),
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("loose.yml"), PathBuf::from("repo")],
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: checked.len(), expected: 2);
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [
            finding("loose.yml", "unknown-input", "input-not-declared-by-action"),
            finding("loose.yml", "shell-name", "unknown-shell-name"),
            finding(
                "repo/.github/workflows/ci.yml",
                "unknown-input",
                "input-not-declared-by-action"
            ),
            finding(
                "repo/.github/workflows/ci.yml",
                "shell-name",
                "unknown-shell-name"
            ),
        ]
    );
    similar_asserts::assert_eq!(actual: checked[1].project.documents().len(), expected: 2);
    similar_asserts::assert_eq!(actual: checked[0].view().analysis, expected: &checked[0].analysis);
}

#[test]
fn no_paths_check_the_current_directory() {
    let file_system = InMemoryFileSystem::new().with_file(".github/workflows/ci.yml", WORKFLOW);
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [
            finding(
                ".github/workflows/ci.yml",
                "missing-local-action",
                "local-action-not-found"
            ),
            finding(
                ".github/workflows/ci.yml",
                "shell-name",
                "unknown-shell-name"
            ),
        ]
    );
}

#[test]
fn a_missing_path_is_a_discovery_error() {
    similar_asserts::assert_eq!(
        actual: check_paths(
            &repository(),
            &NoGitRepository,
            &InMemoryRemoteRepositoryFiles::new(),
            &[PathBuf::from("missing.yml")]
        ),
        expected: Err(CheckError::Discovery(DiscoveryError::PathNotFound(
            PathBuf::from("missing.yml")
        )))
    );
    similar_asserts::assert_eq!(
        actual: check_paths(
            &repository(),
            &NoGitRepository,
            &InMemoryRemoteRepositoryFiles::new(),
            &[PathBuf::from("repo"), PathBuf::from("missing")]
        ),
        expected: Err(CheckError::Discovery(DiscoveryError::PathNotFound(
            PathBuf::from("missing")
        )))
    );
}

struct FailingFileSystem {
    inner: InMemoryFileSystem,
    failing_path: &'static str,
}

impl FailingFileSystem {
    fn check(&self, path: &Path) -> Result<(), FileSystemError> {
        if path == Path::new(self.failing_path) {
            Err(FileSystemError::new(
                path,
                FileSystemFailure::Io(io::ErrorKind::PermissionDenied),
            ))
        } else {
            Ok(())
        }
    }
}

impl FileSystem for FailingFileSystem {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        self.check(path)?;
        self.inner.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.check(path)?;
        self.inner.read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        self.check(path)?;
        self.inner.read_text_file(path)
    }

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_text_file(path)
            .map(String::into_bytes)
            .map_err(io::Error::other)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        self.inner.working_directory()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.check(path)?;
        self.inner.path_with_symbolic_links_resolved(path)
    }
}

fn permission_denied(path: &str) -> FileSystemError {
    FileSystemError::new(
        Path::new(path),
        FileSystemFailure::Io(io::ErrorKind::PermissionDenied),
    )
}

#[test]
fn discovery_failures_stop_the_check_and_unreadable_references_leave_it_incomplete() {
    let failing = |failing_path| FailingFileSystem {
        inner: repository(),
        failing_path,
    };
    similar_asserts::assert_eq!(
        actual: check_paths(
            &failing("repo"),
            &NoGitRepository,
            &InMemoryRemoteRepositoryFiles::new(),
            &[PathBuf::from("repo")]
        ),
        expected: Err(CheckError::Discovery(DiscoveryError::FileSystem(
            permission_denied("repo")
        ))),
    );
    let unreadable_manifest = check_paths(
        &failing("./actions/setup/action.yml"),
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("loose.yml")],
    )
    .unwrap();
    let unreadable: Vec<(String, String, String)> = findings(&unreadable_manifest)
        .into_iter()
        .filter(|(_, rule, _)| rule == "unreadable-local-file")
        .collect();
    similar_asserts::assert_eq!(
        actual: unreadable,
        expected: [finding(
            "loose.yml",
            "unreadable-local-file",
            "local-action-unreadable"
        )],
    );
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&unreadable_manifest[0]),
        expected: [
            (vec![], None, vec![("- uses: ", "actions/checkout@v4")]),
            (vec![], None, vec![("- uses: ", "./actions/setup")]),
        ],
    );
}

#[test]
fn check_errors_describe_their_cause() {
    similar_asserts::assert_eq!(
        actual: CheckError::InvalidBuiltinRules(InvalidRuleDeclaration::DuplicateRuleId(
            actionlint_diagnostic::RuleId::new("shell-name").unwrap()
        ))
        .to_string(),
        expected: "the built-in rules are invalid: rule shell-name is declared twice"
    );
    similar_asserts::assert_eq!(
        actual: CheckError::Discovery(DiscoveryError::PathNotFound(PathBuf::from("a"))).to_string(),
        expected: "a: no such file or directory"
    );
    similar_asserts::assert_eq!(
        actual: CheckError::Resolution(ResolutionError::Project {
            path: PathBuf::from("b"),
            error: actionlint_project_model::ProjectBuilderError::TooManySources,
        })
        .to_string(),
        expected: "b: the project has more sources than u32 ids"
    );
}

#[test]
fn check_applies_the_suppression_policy() {
    let file_system = InMemoryFileSystem::new().with_file(
        "policy/.github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              my.job: # ignore[job-id] -- kept for the deployment dashboard
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
                  - run: echo # ignore[shell-name]
        "#},
    );
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("policy")],
    )
    .unwrap();
    let reported: Vec<(&str, &str)> = checked[0]
        .analysis
        .diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.rule().as_str(), diagnostic.code().as_str()))
        .collect();
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [("unused-suppression", "unused-suppression-selector")]
    );
}

#[test]
fn the_verdict_ranks_rule_defects_over_plugin_failures_over_error_diagnostics() {
    let file_system = InMemoryFileSystem::new()
        .with_file(
            "clean/.github/workflows/ci.yml",
            indoc! {r#"
            on: push
            permissions: {}
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        )
        .with_file(
            "warning/.github/workflows/ci.yml",
            indoc! {r#"
            on:
              push:
                types: [created]
            permissions: {}
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        );
    let clean = check_paths(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("clean")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: check_verdict(&clean),
        expected: CheckVerdict::NoErrorDiagnostics,
    );
    let warning = check_paths(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("warning")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&warning),
        expected: [finding(
            "warning/.github/workflows/ci.yml",
            "events",
            "activity-type-not-of-event"
        )],
    );
    similar_asserts::assert_eq!(
        actual: check_verdict(&warning),
        expected: CheckVerdict::NoErrorDiagnostics,
    );
    let errors = check_paths(
        &repository(),
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: check_verdict(&errors),
        expected: CheckVerdict::ErrorDiagnostics,
    );
    let example_namespace = RuleNamespace::new("example").unwrap();
    let mut failed_plugin = errors.clone();
    failed_plugin[0].plugin_failures = vec![PluginFailure {
        rule: RuleId::in_namespace(&example_namespace, &RuleId::new("step-name").unwrap()),
        plugin: example_namespace,
        document: "repo/.github/workflows/ci.yml".to_owned(),
        cause: PluginFailureCause::Call(PluginCallFailure::ReturnedError {
            message: "no answer".to_owned(),
        }),
    }];
    similar_asserts::assert_eq!(
        actual: check_verdict(&failed_plugin),
        expected: CheckVerdict::PluginFailures,
    );
    let mut defective = failed_plugin.clone();
    defective[0].analysis.rule_defects = vec![
        actionlint_rule_analysis::rule_defects::RuleDefect::UndeclaredCode {
            rule: RuleId::new("shell-name").unwrap(),
            code: "missing".to_owned(),
        },
    ];
    similar_asserts::assert_eq!(
        actual: check_verdict(&defective),
        expected: CheckVerdict::RuleDefects,
    );
}

const CALLS_REMOTE_WORKFLOW: &str = indoc! {r#"
    on: push
    jobs:
      upper:
        uses: octo/flows/.github/workflows/upper.yaml@v1
        with:
          my_input_1: hello
        secrets:
          my_secret_1: hello
    permissions: {}
"#};

fn remote_location(owner: &str, repository: &str, git_ref: &str, path: &str) -> RemoteFileLocation {
    RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: owner.to_owned(),
                name: repository.to_owned(),
            },
            git_ref: git_ref.to_owned(),
        },
        path: path.to_owned(),
    }
}

fn cache_over(
    upstream: InMemoryRemoteRepositoryFiles,
    directory: &Path,
    network_access: NetworkAccess,
) -> CachedRemoteRepositoryFiles<InMemoryRemoteRepositoryFiles, SystemClock> {
    CachedRemoteRepositoryFiles::new(
        upstream,
        SystemClock,
        directory,
        RemoteFileCachePolicy {
            network_access,
            named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
        },
    )
}

#[test]
fn call_site_rules_run_offline_from_a_warm_cache() {
    let cache_directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("warm-cache-check");
    match std::fs::remove_dir_all(&cache_directory) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => panic!("{error}"),
        _ => {}
    }
    let file_system = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/popular.yaml",
            include_str!("testdata/popular_action_inputs.yaml"),
        )
        .with_file("repo/.github/workflows/calls.yaml", CALLS_REMOTE_WORKFLOW);
    let paths = [PathBuf::from("repo")];
    let cold = cache_over(
        InMemoryRemoteRepositoryFiles::new(),
        &cache_directory,
        NetworkAccess::Offline,
    );
    let unwarmed = check_paths(&file_system, &NoGitRepository, &cold, &paths).unwrap();
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&unwarmed[0]),
        expected: [
            (
                vec![],
                None,
                vec![("uses: ", "octo/flows/.github/workflows/upper.yaml@v1")]
            ),
            (vec![], None, vec![("- uses: ", "actions/cache@v6")]),
        ],
    );
    let online = cache_over(
        InMemoryRemoteRepositoryFiles::new()
            .with_file(
                &remote_location("actions", "cache", "v6", "action.yml"),
                include_str!("testdata/actions_cache_v6_action.yml"),
            )
            .with_file(
                &remote_location("octo", "flows", "v1", ".github/workflows/upper.yaml"),
                include_str!("testdata/workflow_call_upper_case_reusable_upper.yaml"),
            ),
        &cache_directory,
        NetworkAccess::Online,
    );
    let warmed = check_paths(&file_system, &NoGitRepository, &online, &paths).unwrap();
    let offline = cache_over(
        InMemoryRemoteRepositoryFiles::new(),
        &cache_directory,
        NetworkAccess::Offline,
    );
    let from_cache = check_paths(&file_system, &NoGitRepository, &offline, &paths).unwrap();
    similar_asserts::assert_eq!(actual: offline.upstream().fetches(), expected: []);
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&from_cache[0]),
        expected: [],
    );
    similar_asserts::assert_eq!(actual: findings(&from_cache), expected: findings(&warmed));
    let call_sites: Vec<(String, String, String)> = findings(&from_cache)
        .into_iter()
        .filter(|(_, rule, _)| rule != "unpinned-reference")
        .collect();
    similar_asserts::assert_eq!(
        actual: call_sites,
        expected: [
            finding(
                "repo/.github/workflows/calls.yaml",
                "workflow-call",
                "required-input-not-supplied"
            ),
            finding(
                "repo/.github/workflows/calls.yaml",
                "workflow-call",
                "required-secret-not-supplied"
            ),
            finding(
                "repo/.github/workflows/popular.yaml",
                "required-input",
                "required-input-not-supplied"
            ),
            finding(
                "repo/.github/workflows/popular.yaml",
                "unknown-input",
                "input-not-declared-by-action"
            ),
        ],
    );
    let in_dependency: Vec<(String, String, String)> = findings(&from_cache)
        .into_iter()
        .filter(|(file, _, _)| file.starts_with("github.com/"))
        .collect();
    similar_asserts::assert_eq!(actual: in_dependency, expected: []);
    std::fs::remove_dir_all(&cache_directory).unwrap();
}

struct GitIgnoringBuildOutput;

impl GitRepository for GitIgnoringBuildOutput {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::Matched(
            paths
                .iter()
                .filter(|path| path.ends_with(".mjs"))
                .cloned()
                .collect(),
        ))
    }
}

const BUILD_OUTPUT_MANIFEST: &str = indoc! {r#"
    name: n
    description: d
    runs: { using: node24, main: action.mjs }
"#};

/// The suppressed form is the `runs` line of the Go implementation's action manifest.
///
/// - [`action.yml`, line 143][suppressed-runs]
///
/// [suppressed-runs]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/action.yml#L143
const SUPPRESSED_BUILD_OUTPUT_MANIFEST: &str = indoc! {r#"
    name: n
    description: d
    runs: { using: node24, main: action.mjs } # actionlint:ignore missing-file -- action.mjs is generated when building the release bundle.
"#};

fn checked_manifest(manifest: &str, git: &dyn GitRepository) -> Vec<(String, String, String)> {
    let file_system = InMemoryFileSystem::new().with_file("repo/action.yml", manifest);
    findings(
        &check_paths(
            &file_system,
            git,
            &InMemoryRemoteRepositoryFiles::new(),
            &[PathBuf::from("repo")],
        )
        .unwrap(),
    )
}

#[test]
fn missing_execution_files_are_inspected_after_resolution() {
    similar_asserts::assert_eq!(
        actual: checked_manifest(BUILD_OUTPUT_MANIFEST, &GitIgnoringBuildOutput),
        expected: [finding(
            "repo/action.yml",
            "missing-file",
            "execution-file-is-unbuilt-output"
        )]
    );
    similar_asserts::assert_eq!(
        actual: checked_manifest(BUILD_OUTPUT_MANIFEST, &NoGitRepository),
        expected: [finding(
            "repo/action.yml",
            "missing-file",
            "execution-file-missing"
        )]
    );
    similar_asserts::assert_eq!(
        actual: checked_manifest(SUPPRESSED_BUILD_OUTPUT_MANIFEST, &GitIgnoringBuildOutput),
        expected: []
    );
}

const LINKED_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo build
"#};

struct WorkflowDirectoryWithSymbolicLinks {
    inner: InMemoryFileSystem,
}

impl FileSystem for WorkflowDirectoryWithSymbolicLinks {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        self.inner.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        let mut entries = self.inner.read_directory(path)?;
        if path == Path::new("repo/.github/workflows") {
            for (name, kind) in [
                ("linked.yml", DirectoryEntryKind::SymbolicLink),
                ("dangling.yml", DirectoryEntryKind::SymbolicLink),
                ("linked.txt", DirectoryEntryKind::SymbolicLink),
                ("pipe.yml", DirectoryEntryKind::Other),
            ] {
                entries.push(DirectoryEntry {
                    name: name.to_owned(),
                    kind,
                });
            }
        }
        Ok(entries)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        if path == Path::new("repo/.github/workflows/linked.yml") {
            return self
                .inner
                .read_text_file(Path::new("repo/workflow-sources/target.yml"));
        }
        self.inner.read_text_file(path)
    }

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_text_file(path)
            .map(String::into_bytes)
            .map_err(io::Error::other)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        self.inner.working_directory()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.inner.path_with_symbolic_links_resolved(path)
    }
}

#[test]
fn a_symbolic_link_in_the_workflows_directory_is_reported_outside_git() {
    let file_system = WorkflowDirectoryWithSymbolicLinks {
        inner: InMemoryFileSystem::new()
            .with_file("repo/.github/workflows/ci.yml", LINKED_WORKFLOW)
            .with_file("repo/workflow-sources/target.yml", LINKED_WORKFLOW),
    };
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [finding(
            "repo/.github/workflows/linked.yml",
            "symbolic-link-workflow",
            "workflow-file-is-symbolic-link"
        )]
    );
    similar_asserts::assert_eq!(
        actual: checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        expected: [
            "\"repo/.github/workflows/pipe.yml\" is neither a regular file nor a directory, and the check skipped it",
            "\"repo/.github/workflows/dangling.yml\" is a symbolic link that the check cannot read, and the check skipped it: repo/.github/workflows/dangling.yml: entity not found"
        ]
    );
}

struct GitListingASymbolicLink;

impl GitRepository for GitListingASymbolicLink {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::Listed(vec![
            GitListedFile {
                path: ".github/workflows/ci.yml".to_owned(),
                recorded_mode: GitRecordedMode::Tracked(GitFileMode::RegularFile),
            },
            GitListedFile {
                path: ".github/workflows/linked.yml".to_owned(),
                recorded_mode: GitRecordedMode::Tracked(GitFileMode::SymbolicLink),
            },
            GitListedFile {
                path: ".github/workflows/dangling.yml".to_owned(),
                recorded_mode: GitRecordedMode::Tracked(GitFileMode::SymbolicLink),
            },
        ]))
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
    }
}

#[test]
fn a_symbolic_link_in_the_workflows_directory_is_reported_from_the_git_listing() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", LINKED_WORKFLOW)
        .with_file("repo/.github/workflows/linked.yml", LINKED_WORKFLOW);
    let checked = check_paths(
        &file_system,
        &GitListingASymbolicLink,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [finding(
            "repo/.github/workflows/linked.yml",
            "symbolic-link-workflow",
            "workflow-file-is-symbolic-link"
        )]
    );
    similar_asserts::assert_eq!(
        actual: checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        expected: [
            "\"repo/.github/workflows/dangling.yml\" is a symbolic link that the check cannot read, and the check skipped it: repo/.github/workflows/dangling.yml: entity not found"
        ]
    );
}

#[test]
fn an_offline_reference_used_by_two_steps_is_one_note_with_both_places() {
    let cache_directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("offline-two-steps-check");
    match std::fs::remove_dir_all(&cache_directory) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => panic!("{error}"),
        _ => {}
    }
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
                  - name: Check out a second copy
                    uses: actions/checkout@v4
                    with:
                      path: second
        "#},
    );
    let offline = cache_over(
        InMemoryRemoteRepositoryFiles::new(),
        &cache_directory,
        NetworkAccess::Offline,
    );
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &offline,
        &[PathBuf::from("repo")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [(
            vec![],
            None,
            vec![
                ("- uses: ", "actions/checkout@v4"),
                ("uses: ", "actions/checkout@v4"),
            ]
        )],
    );
}

fn workflow_named(name: &str) -> String {
    formatdoc! {r#"
        name: {name}
        on: push
        permissions: {{}}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#}
}

#[test]
fn a_workflow_named_like_a_sibling_workflow_is_reported_when_only_it_is_checked() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", workflow_named("CI"))
        .with_file("repo/.github/workflows/nightly.yml", workflow_named("ci"));
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo/.github/workflows/ci.yml")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: document_names(&checked[0]),
        expected: ["repo/.github/workflows/ci.yml"],
    );
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [finding(
            "repo/.github/workflows/ci.yml",
            "duplicate-workflow-name",
            "workflow-name-used-twice"
        )],
    );
}

fn document_names(checked: &CheckedProject) -> Vec<&str> {
    checked
        .project
        .documents()
        .iter()
        .map(|document| document.source().name())
        .collect()
}

#[test]
fn a_workflow_its_called_workflow_and_its_local_action_are_one_project() {
    let file_system = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/called.yml
                    with:
                      undeclared: value
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v4
                      - uses: ./actions/setup
                        with:
                          undeclared: value
            "#},
        )
        .with_file(
            "repo/.github/workflows/called.yml",
            indoc! {r#"
                on:
                  workflow_call:
                    inputs:
                      name:
                        type: string
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo build
            "#},
        )
        .with_file("repo/actions/setup/action.yml", MANIFEST);
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo/.github/workflows/ci.yml")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: document_names(&checked[0]),
        expected: [
            "repo/.github/workflows/ci.yml",
            "repo/actions/setup/action.yml",
            "repo/.github/workflows/called.yml",
        ],
    );
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [
            finding(
                "repo/.github/workflows/ci.yml",
                "workflow-call",
                "input-not-declared-by-workflow"
            ),
            finding(
                "repo/.github/workflows/ci.yml",
                "unknown-input",
                "input-not-declared-by-action"
            ),
        ],
    );
}

type FindingWithItsCalls<'checked> = (
    &'checked str,
    &'checked str,
    Vec<TextBeforeOnTheLineAndTextUnderTheSpan<'checked>>,
);

fn findings_with_the_calls_they_are_reported_through(
    checked: &[CheckedProject],
) -> Vec<FindingWithItsCalls<'_>> {
    checked
        .iter()
        .flat_map(|checked| {
            checked.analysis.diagnostics.iter().map(|diagnostic| {
                (
                    checked
                        .project
                        .source(diagnostic.origin().source)
                        .unwrap()
                        .name(),
                    diagnostic.code().as_str(),
                    diagnostic
                        .reported_through()
                        .iter()
                        .map(|location| {
                            text_before_on_the_line_and_text_under_the_span(
                                &checked.project,
                                *location,
                            )
                        })
                        .collect(),
                )
            })
        })
        .collect()
}

#[test]
fn a_named_workflow_and_its_directory_give_the_same_findings_for_a_shared_composite_action() {
    let file_system = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  linux:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v4
                      - uses: ./actions/docker-step
                  windows:
                    runs-on: windows-latest
                    steps:
                      - uses: actions/checkout@v4
                      - name: Run the container on Windows
                        uses: ./actions/docker-step
            "#},
        )
        .with_file(
            "repo/actions/docker-step/action.yml",
            indoc! {r#"
                name: Docker step
                description: Run a container
                runs:
                  using: composite
                  steps:
                    - uses: docker://alpine:3
            "#},
        );
    for paths in [
        &["repo/.github/workflows/ci.yml"][..],
        &["repo/.github/workflows"][..],
        &["repo"][..],
        &[
            "repo/actions/docker-step/action.yml",
            "repo/.github/workflows/ci.yml",
        ][..],
    ] {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let checked = check_paths(
            &file_system,
            &NoGitRepository,
            &InMemoryRemoteRepositoryFiles::new(),
            &paths,
        )
        .unwrap();
        similar_asserts::assert_eq!(
            actual: findings_with_the_calls_they_are_reported_through(&checked),
            expected: [(
                "repo/actions/docker-step/action.yml",
                "container-action-on-runner-without-linux",
                vec![("uses: ", "./actions/docker-step")]
            )],
            "{paths:?}"
        );
    }
}

const REMOTE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn file_of_the_shared_repository_at_the_remote_commit(path: &str) -> CommittedFileLocation {
    CommittedFileLocation {
        commit: RemoteCommit {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: "octo-org".to_owned(),
                name: "shared".to_owned(),
            },
            commit: CommitId::parse(REMOTE_COMMIT).unwrap(),
        },
        path: path.to_owned(),
    }
}

#[test]
fn a_wrong_input_type_between_two_remote_workflows_blocks_the_check() {
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        formatdoc! {r#"
            on: push
            permissions: {{}}
            jobs:
              call:
                uses: octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}
        "#},
    );
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_file_at_commit(
            &file_of_the_shared_repository_at_the_remote_commit(".github/workflows/caller.yml"),
            indoc! {r#"
                on:
                  workflow_call:
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/called.yml
                    with:
                      qty: bananas
            "#},
        )
        .with_file_at_commit(
            &file_of_the_shared_repository_at_the_remote_commit(".github/workflows/called.yml"),
            indoc! {r#"
                on:
                  workflow_call:
                    inputs:
                      qty:
                        type: number
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo build
            "#},
        );
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &remote,
        &[PathBuf::from("repo")],
    )
    .unwrap();
    let findings_with_blocking: Vec<(&str, &str, Blocking)> = checked[0]
        .analysis
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                checked[0]
                    .project
                    .source(diagnostic.origin().source)
                    .unwrap()
                    .name(),
                diagnostic.code().as_str(),
                diagnostic.blocking(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: findings_with_blocking,
        expected: [(
            "repo/.github/workflows/ci.yml",
            "input-value-does-not-match-input-type",
            Blocking::BlocksTheCheck
        )],
    );
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [],
    );
    similar_asserts::assert_eq!(
        actual: check_verdict(&checked),
        expected: CheckVerdict::ErrorDiagnostics,
    );
}

#[test]
fn a_trapping_plugin_gives_the_plugin_failures_verdict() {
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        indoc! {r#"
            # plugin-trap
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - name: Named step
                    run: echo named
        "#},
    );
    let component = host_protocol_probe_plugin_component();
    let file_system = file_system.with_file_of_bytes(component.path(), component.bytes());
    let loader = WasmtimeRuleProviderLoader::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemory,
    );
    let plugins = load_plugins(
        &[ConfiguredPlugin::component(
            component.path(),
            "{}".to_owned(),
        )],
        &file_system,
        &loader,
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let checked = check_paths_with_plugins(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo")],
        &plugins,
    )
    .unwrap();
    let failures: Vec<(&str, &str, &str)> = checked[0]
        .plugin_failures
        .iter()
        .map(|failure| {
            (
                failure.plugin.as_str(),
                failure.rule.as_str(),
                failure.document.as_str(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: failures,
        expected: [(
            "misbehaving",
            "misbehaving:misbehave",
            "repo/.github/workflows/ci.yml"
        )],
    );
    similar_asserts::assert_eq!(
        actual: checked[0].analysis.completeness.reasons_for_incompleteness(),
        expected: checked[0]
            .plugin_failures
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
    );
    similar_asserts::assert_eq!(
        actual: check_verdict(&checked),
        expected: CheckVerdict::PluginFailures,
    );
}

#[test]
fn a_check_of_the_entry_alone_reports_an_invalid_remote_path_behind_a_local_call_without_fetching()
{
    let file_system = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/entry.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/first.yml
            "#},
        )
        .with_file(
            "repo/.github/workflows/first.yml",
            indoc! {r#"
                on: workflow_call
                permissions: {}
                jobs:
                  build:
                    uses: owner/repo/workflows/build.yml@v1
            "#},
        );
    let remote = InMemoryRemoteRepositoryFiles::new();
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &remote,
        &[PathBuf::from("repo/.github/workflows/entry.yml")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked)
            .into_iter()
            .filter(|(_, rule, _)| rule.starts_with("workflow-call") || rule.starts_with("reusable-workflow-path"))
            .collect::<Vec<_>>(),
        expected: [finding(
            "repo/.github/workflows/first.yml",
            "reusable-workflow-path",
            "reusable-workflow-outside-workflows-directory"
        )]
    );
    similar_asserts::assert_eq!(
        actual: (remote.resolutions(), remote.fetches()),
        expected: (Vec::new(), Vec::new())
    );
}

#[test]
fn a_remote_callee_that_calls_a_local_workflow_outside_the_workflows_directory_fetches_no_further()
{
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/entry.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: octo/flows/.github/workflows/callee.yml@v1
        "#},
    );
    let callee = remote_location("octo", "flows", "v1", ".github/workflows/callee.yml");
    let remote = InMemoryRemoteRepositoryFiles::new().with_file(
        &callee,
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              outside:
                uses: ./outside.yml
        "#},
    );
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &remote,
        &[PathBuf::from("repo/.github/workflows/entry.yml")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked)
            .into_iter()
            .filter(|(_, rule, _)| rule == "workflow-call" || rule == "reusable-workflow-path")
            .collect::<Vec<_>>(),
        expected: [
            finding(
                "repo/.github/workflows/entry.yml",
                "reusable-workflow-path",
                "reusable-workflow-outside-workflows-directory"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: remote
            .fetches()
            .into_iter()
            .map(|location| location.path)
            .collect::<Vec<_>>(),
        expected: [".github/workflows/callee.yml"]
    );
}

/// GitHub rejects a file whose YAML events pass the runner limit and reads nothing past it.
#[test]
fn a_workflow_past_the_yaml_event_limit_has_only_the_limit_finding() {
    let pairs: String = (0..25_100)
        .map(|index| format!("  K{index}: v\n"))
        .collect();
    let workflow = formatdoc! {r#"
        on: push
        permissions: {{}}
        env:
        {pairs}jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    let file_system =
        InMemoryFileSystem::new().with_file("repo/.github/workflows/large.yml", &workflow);
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo/.github/workflows/large.yml")],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings(&checked),
        expected: [finding(
            "repo/.github/workflows/large.yml",
            "syntax-check",
            "template-limit-exceeded"
        )]
    );
}

/// The runner loads the manifest of a `$/` or remote action when it sets up the job, before any
/// step `if` runs, and the manifest of a `./` action when the step runs.
///
/// - [`ActionManager.cs`, lines 272 to 280][prepare-actions]
///
/// [prepare-actions]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManager.cs#L272-L280
#[test]
fn a_manifest_load_failure_of_a_self_or_remote_action_stays_under_a_skipped_step() {
    let manifest = indoc! {r#"
        name: n
        description: d
        runs:
          using: node99
          main: index.js
    "#};
    let file_system = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  skipped-steps:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v6
                      - if: false
                        uses: $/self-action
                      - if: false
                        uses: octo/remote@v1
                      - if: false
                        uses: ./workspace-action
                  skipped-job:
                    if: false
                    runs-on: ubuntu-latest
                    steps:
                      - uses: $/action-of-a-skipped-job
            "#},
        )
        .with_file("repo/self-action/action.yml", manifest)
        .with_file("repo/workspace-action/action.yml", manifest)
        .with_file("repo/action-of-a-skipped-job/action.yml", manifest);
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_file(
            &remote_location("octo", "remote", "v1", "action.yml"),
            manifest,
        )
        .with_file(
            &remote_location("actions", "checkout", "v6", "action.yml"),
            indoc! {r#"
                name: checkout
                description: d
                runs:
                  using: node24
                  main: index.js
            "#},
        );
    let checked = check_paths(
        &file_system,
        &NoGitRepository,
        &remote,
        &[PathBuf::from("repo/.github/workflows/ci.yml")],
    )
    .unwrap();
    let mut kept: Vec<(String, String)> = checked
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.code().as_str() == "disallowed-value")
                .map(|diagnostic| {
                    (
                        checked
                            .project
                            .source(diagnostic.origin().source)
                            .unwrap()
                            .name()
                            .to_owned(),
                        diagnostic
                            .reported_through()
                            .iter()
                            .chain(diagnostic.found_inside())
                            .map(|call| {
                                checked
                                    .project
                                    .source(call.source)
                                    .unwrap()
                                    .slice(call.span)
                                    .unwrap()
                                    .to_owned()
                            })
                            .collect::<Vec<_>>()
                            .join(", "),
                    )
                })
        })
        .collect();
    kept.sort();
    similar_asserts::assert_eq!(
        actual: kept,
        expected: [
            ("repo/.github/workflows/ci.yml".to_owned(), "node99".to_owned()),
            ("repo/self-action/action.yml".to_owned(), "$/self-action".to_owned()),
        ]
    );
}
