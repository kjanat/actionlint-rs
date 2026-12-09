use indoc::indoc;
use std::io;
use std::path::{Path, PathBuf};

use actionlint::diagnostic::Blocking;
use actionlint::{
    AnalysisReport, CheckError, CheckVerdict, CheckedProject, InMemoryFileSystem,
    InMemoryRemoteRepositoryFiles, JsonIncompletenessNote, check_paths, check_verdict, json_report,
};
use actionlint_host_interfaces::{
    DirectoryEntry, DirectoryEntryKind, EntryKindAfterFollowingLinks, FileSystem, FileSystemError,
    FileSystemFailure, GitError, GitFileMode, GitIgnoreFileMatches, GitListedFile, GitRecordedMode,
    GitRepository, GitWorkingTreeListing, RemoteFileLocation, RemoteRepository,
    RemoteRepositoryHost, RemoteRevision, SystemClock,
};
use actionlint_project_discovery::DiscoveryError;
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy, ResolutionError,
};
use actionlint_rule_api::InvalidRuleDeclaration;
use std::collections::BTreeSet;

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
        &OutsideGit,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("loose.yml"), PathBuf::from("repo")],
    )
    .unwrap();
    assert_eq!(checked.len(), 2);
    assert_eq!(
        findings(&checked),
        [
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
    assert_eq!(checked[1].project.documents().len(), 2);
    assert_eq!(checked[0].view().analysis, &checked[0].analysis);
}

#[test]
fn no_paths_check_the_current_directory() {
    let file_system = InMemoryFileSystem::new().with_file(".github/workflows/ci.yml", WORKFLOW);
    let checked = check_paths(
        &file_system,
        &OutsideGit,
        &InMemoryRemoteRepositoryFiles::new(),
        &[],
    )
    .unwrap();
    assert_eq!(
        findings(&checked),
        [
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
    assert_eq!(
        check_paths(
            &repository(),
            &OutsideGit,
            &InMemoryRemoteRepositoryFiles::new(),
            &[PathBuf::from("missing.yml")]
        ),
        Err(CheckError::Discovery(DiscoveryError::PathNotFound(
            PathBuf::from("missing.yml")
        )))
    );
    assert_eq!(
        check_paths(
            &repository(),
            &OutsideGit,
            &InMemoryRemoteRepositoryFiles::new(),
            &[PathBuf::from("repo"), PathBuf::from("missing")]
        ),
        Err(CheckError::Discovery(DiscoveryError::PathNotFound(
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
    assert_eq!(
        check_paths(
            &failing("repo"),
            &OutsideGit,
            &InMemoryRemoteRepositoryFiles::new(),
            &[PathBuf::from("repo")]
        ),
        Err(CheckError::Discovery(DiscoveryError::FileSystem(
            permission_denied("repo")
        )))
    );
    let unreadable_manifest = check_paths(
        &failing("./actions/setup/action.yml"),
        &OutsideGit,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("loose.yml")],
    )
    .unwrap();
    let unreadable: Vec<(&str, &str)> = unreadable_manifest[0]
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "unreadable-local-file")
        .map(|diagnostic| (diagnostic.code().as_str(), diagnostic.message()))
        .collect();
    assert_eq!(
        unreadable,
        [(
            "local-action-unreadable",
            "the check could not read local action \"./actions/setup\": ./actions/setup/action.yml: permission denied"
        )]
    );
    assert_eq!(
        unreadable_manifest[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        [
            "\"actions/checkout@v4\" names no action or workflow file at its ref, so its contract is unknown",
            "\"./actions/setup\" could not be read, so its contract is unknown: ./actions/setup/action.yml: permission denied",
            "rules invalid-output-file and shellcheck cannot check the run scripts under shell \"fish\", a shell other than bash and sh in loose.yml",
        ]
    );
}

#[test]
fn check_errors_describe_their_cause() {
    assert_eq!(
        CheckError::InvalidBuiltinRules(InvalidRuleDeclaration::DuplicateRuleId(
            actionlint_diagnostic::RuleId::new("shell-name").unwrap()
        ))
        .to_string(),
        "the built-in rules are invalid: rule shell-name is declared twice"
    );
    assert_eq!(
        CheckError::Discovery(DiscoveryError::PathNotFound(PathBuf::from("a"))).to_string(),
        "a: no such file or directory"
    );
    assert_eq!(
        CheckError::Resolution(ResolutionError::Project {
            path: PathBuf::from("b"),
            error: actionlint_project_model::ProjectBuilderError::TooManySources,
        })
        .to_string(),
        "b: the project has more sources than u32 ids"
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
        &OutsideGit,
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
    assert_eq!(
        reported,
        [("unused-suppression", "unused-suppression-selector")]
    );
}

#[test]
fn the_verdict_ranks_rule_defects_over_error_diagnostics() {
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
        &OutsideGit,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("clean")],
    )
    .unwrap();
    assert_eq!(check_verdict(&clean), CheckVerdict::NoErrorDiagnostics);
    let warning = check_paths(
        &file_system,
        &OutsideGit,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("warning")],
    )
    .unwrap();
    assert_eq!(warning[0].analysis.diagnostics.len(), 1);
    assert_eq!(check_verdict(&warning), CheckVerdict::NoErrorDiagnostics);
    let errors = check_paths(
        &repository(),
        &OutsideGit,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo")],
    )
    .unwrap();
    assert_eq!(check_verdict(&errors), CheckVerdict::ErrorDiagnostics);
    let mut defective = errors.clone();
    defective[0].analysis = AnalysisReport {
        rule_defects: vec![actionlint_rule_api::RuleDefect::UndeclaredCode {
            rule: actionlint_diagnostic::RuleId::new("shell-name").unwrap(),
            code: "missing",
        }],
        ..defective[0].analysis.clone()
    };
    assert_eq!(check_verdict(&defective), CheckVerdict::RuleDefects);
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

fn messages(checked: &[CheckedProject]) -> Vec<(String, String, Option<String>)> {
    checked
        .iter()
        .flat_map(|checked| {
            checked.analysis.diagnostics.iter().map(|diagnostic| {
                (
                    diagnostic.code().to_string(),
                    diagnostic.message().to_owned(),
                    diagnostic.help().map(str::to_owned),
                )
            })
        })
        .collect()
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
    let unwarmed = check_paths(&file_system, &OutsideGit, &cold, &paths).unwrap();
    assert_eq!(
        unwarmed[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        [
            "\"octo/flows/.github/workflows/upper.yaml@v1\" is not in the cache and the check runs offline, so its contract is unknown",
            "\"actions/cache@v6\" is not in the cache and the check runs offline, so its contract is unknown",
        ]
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
    let warmed = check_paths(&file_system, &OutsideGit, &online, &paths).unwrap();
    let offline = cache_over(
        InMemoryRemoteRepositoryFiles::new(),
        &cache_directory,
        NetworkAccess::Offline,
    );
    let from_cache = check_paths(&file_system, &OutsideGit, &offline, &paths).unwrap();
    assert_eq!(offline.upstream().fetches(), []);
    assert!(from_cache[0].analysis.completeness.is_complete());
    assert_eq!(messages(&from_cache), messages(&warmed));
    assert_eq!(from_cache[0].hidden_remote_findings, 1);
    let call_sites: Vec<(String, String, Option<String>)> = messages(&from_cache)
        .into_iter()
        .filter(|(code, _, _)| {
            !code.starts_with("action-not-pinned")
                && !code.starts_with("reusable-workflow-not-pinned")
        })
        .collect();
    assert_eq!(
        call_sites,
        [
            (
                "required-input-not-supplied".to_owned(),
                "input \"MY_INPUT_2\" is required by reusable workflow \"octo/flows/.github/workflows/upper.yaml@v1\"".to_owned(),
                Some("supply it under \"with\"".to_owned())
            ),
            (
                "required-secret-not-supplied".to_owned(),
                "secret \"MY_SECRET_2\" is required by reusable workflow \"octo/flows/.github/workflows/upper.yaml@v1\"".to_owned(),
                Some("pass it under \"secrets\" or pass \"secrets: inherit\"".to_owned())
            ),
            (
                "required-input-not-supplied".to_owned(),
                "action \"actions/cache@v6\" requires input \"key\", which has no default".to_owned(),
                Some("supply it under \"with\"".to_owned())
            ),
            (
                "input-not-declared-by-action".to_owned(),
                "input \"keys\" is not declared by action \"actions/cache@v6\"".to_owned(),
                Some("it accepts \"enableCrossOsArchive\", \"fail-on-cache-miss\", \"key\", \"lookup-only\", \"path\", \"restore-keys\", \"save-always\", \"upload-chunk-size\"".to_owned())
            ),
        ]
    );
    let in_dependency: Vec<(String, Blocking)> = from_cache[0]
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            from_cache[0]
                .project
                .source(diagnostic.origin().source)
                .is_some_and(|source| source.name().starts_with("github.com/"))
        })
        .map(|diagnostic| (diagnostic.code().to_string(), diagnostic.blocking()))
        .collect();
    assert_eq!(in_dependency, Vec::<(String, Blocking)>::new());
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
    assert_eq!(
        checked_manifest(BUILD_OUTPUT_MANIFEST, &GitIgnoringBuildOutput),
        [finding(
            "repo/action.yml",
            "missing-file",
            "execution-file-is-unbuilt-output"
        )]
    );
    assert_eq!(
        checked_manifest(BUILD_OUTPUT_MANIFEST, &OutsideGit),
        [finding(
            "repo/action.yml",
            "missing-file",
            "execution-file-missing"
        )]
    );
    assert_eq!(
        checked_manifest(SUPPRESSED_BUILD_OUTPUT_MANIFEST, &GitIgnoringBuildOutput),
        []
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
        &OutsideGit,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repo")],
    )
    .unwrap();
    assert_eq!(
        findings(&checked),
        [finding(
            "repo/.github/workflows/linked.yml",
            "symbolic-link-workflow",
            "workflow-file-is-symbolic-link"
        )]
    );
    assert_eq!(
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        [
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
    assert_eq!(
        findings(&checked),
        [finding(
            "repo/.github/workflows/linked.yml",
            "symbolic-link-workflow",
            "workflow-file-is-symbolic-link"
        )]
    );
    assert_eq!(
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        [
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
                  - uses: actions/checkout@v4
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
        &OutsideGit,
        &offline,
        &[PathBuf::from("repo")],
    )
    .unwrap();
    let views: Vec<_> = checked.iter().map(CheckedProject::view).collect();
    let notes: Vec<(String, Vec<String>)> = json_report(&views)
        .reasons_for_incompleteness
        .into_iter()
        .map(|note| match note {
            JsonIncompletenessNote::Reason { reason, locations }
            | JsonIncompletenessNote::RulesSkipped {
                reason, locations, ..
            } => (
                reason,
                locations
                    .into_iter()
                    .map(|location| {
                        let start = location.start.unwrap();
                        let end = location.end.unwrap();
                        format!(
                            "{}:{}:{}-{}:{}",
                            location.file.unwrap(),
                            start.line,
                            start.column,
                            end.line,
                            end.column
                        )
                    })
                    .collect(),
            ),
        })
        .collect();
    assert_eq!(
        notes,
        [(
            "\"actions/checkout@v4\" is not in the cache and the check runs offline, so its contract is unknown".to_owned(),
            vec![
                "repo/.github/workflows/ci.yml:7:15-7:34".to_owned(),
                "repo/.github/workflows/ci.yml:8:15-8:34".to_owned(),
            ]
        )]
    );
    assert_eq!(
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        [
            "\"actions/checkout@v4\" is not in the cache and the check runs offline, so its contract is unknown"
        ]
    );
}
