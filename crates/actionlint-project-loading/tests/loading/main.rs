use indoc::indoc;
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint_project_loading::host_ports::DirectoryEntry;
use actionlint_project_loading::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::FileSystemFailure;
use actionlint_project_loading::host_ports::GitError;
use actionlint_project_loading::host_ports::GitFileMode;
use actionlint_project_loading::host_ports::GitIgnoreFileMatches;
use actionlint_project_loading::host_ports::GitListedFile;
use actionlint_project_loading::host_ports::GitRecordedMode;
use actionlint_project_loading::host_ports::GitRepository;
use actionlint_project_loading::host_ports::GitWorkingTreeListing;
use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_loading::hosts_without_effects::NoGitRepository;
use actionlint_project_loading::loading::DiscoveredProject;
use actionlint_project_loading::loading::DiscoveryError;
use actionlint_project_loading::loading::RequestedFileInProjectRoot;
use actionlint_project_loading::loading::RequestedPathsInProjectRoot;
use actionlint_project_loading::loading::discover_directory_selecting;
use actionlint_project_loading::loading::discover_requested_paths;
use actionlint_project_loading::loading::inspect_action_execution_files;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::RepositoryFileMode;
use actionlint_project_model::RepositoryFileModes;
use actionlint_project_model::RepositoryFileScope;
use actionlint_project_model::RepositoryPathPresence;
use actionlint_project_model::UnavailableRepositoryFileModes;
use actionlint_project_model::UnknownRepositoryPathPresence;
use actionlint_project_model::cancellation::AnalysisCancellation;
use actionlint_workflow_documents::model::DocumentKind;

mod discovery_cancellation;
mod project_inputs_in_located_roots;
mod project_roots;
mod workflow_name_inventory;

struct FixedGitListing(Result<GitWorkingTreeListing, GitError>);

impl GitRepository for FixedGitListing {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        self.0.clone()
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    }
}

struct FixedIgnoreMatches(Result<GitIgnoreFileMatches, GitError>);

impl GitRepository for FixedIgnoreMatches {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        self.0.clone()
    }
}

fn listed(path: &str, recorded_mode: GitRecordedMode) -> GitListedFile {
    GitListedFile {
        path: path.to_owned(),
        recorded_mode,
    }
}

fn tracked(path: &str, mode: GitFileMode) -> GitListedFile {
    listed(path, GitRecordedMode::Tracked(mode))
}

fn documents(project: &Project) -> Vec<(String, DocumentKind, DocumentRole)> {
    project
        .documents()
        .iter()
        .map(|document| {
            (
                document.source().name().to_owned(),
                document.kind(),
                document.role(),
            )
        })
        .collect()
}

fn workflow(name: &str) -> (String, DocumentKind, DocumentRole) {
    (
        name.to_owned(),
        DocumentKind::Workflow,
        DocumentRole::WorkflowInWorkflowsDirectory,
    )
}

fn manifest(name: &str) -> (String, DocumentKind, DocumentRole) {
    (
        name.to_owned(),
        DocumentKind::ActionManifest,
        DocumentRole::ActionManifestByFileName,
    )
}

fn repository() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", "on: push\n")
        .with_file("repo/.github/workflows/notes.md", "# notes\n")
        .with_file("repo/.github/workflows/nested/deep.yml", "on: push\n")
        .with_file("repo/actions/setup/action.yaml", "name: setup\n")
        .with_file("repo/action.yml", "name: root\n")
        .with_file("repo/.git/hooks/action.yml", "name: hook\n")
        .with_file("repo/scripts/run.sh", "echo\n")
}

fn built(discovered: DiscoveredProject) -> Project {
    discovered.into_builder().build()
}

#[test]
fn git_listing_selects_the_candidates_and_records_their_modes() {
    let git = FixedGitListing(Ok(GitWorkingTreeListing::Listed(vec![
        tracked(".github/workflows/ci.yml", GitFileMode::RegularFile),
        tracked(".github/workflows/deleted.yml", GitFileMode::RegularFile),
        tracked(
            ".github/workflows/nested/deep.yml",
            GitFileMode::RegularFile,
        ),
        tracked("action.yml", GitFileMode::RegularFile),
        listed("actions/setup/action.yaml", GitRecordedMode::Untracked),
        tracked("scripts/run.sh", GitFileMode::ExecutableFile),
        tracked("scripts/link", GitFileMode::SymbolicLink),
        tracked("vendor/module", GitFileMode::Submodule),
    ])));
    let discovered =
        discover_directory_selecting(&repository(), &git, Path::new("repo"), &|_| true).unwrap();
    similar_asserts::assert_eq!(actual: discovered.root(), expected: Path::new("repo"));
    similar_asserts::assert_eq!(
        actual: ["action.yml", "scripts/run.sh"]
            .map(|path| discovered.document_at(path).map(|document| document.kind)),
        expected: [Some(DocumentKind::ActionManifest), None]
    );
    let project = built(discovered);
    similar_asserts::assert_eq!(
        actual: documents(&project),
        expected: [
            workflow("repo/.github/workflows/ci.yml"),
            manifest("repo/action.yml"),
            manifest("repo/actions/setup/action.yaml"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: project.repository_file_mode("scripts/run.sh"),
        expected: Some(RepositoryFileMode::ExecutableFile)
    );
    similar_asserts::assert_eq!(
        actual: project.repository_file_mode("action.yml"),
        expected: Some(RepositoryFileMode::NonExecutableFile)
    );
    similar_asserts::assert_eq!(
        actual: project.repository_file_mode("scripts/link"),
        expected: Some(RepositoryFileMode::SymbolicLink)
    );
    similar_asserts::assert_eq!(
        actual: project.repository_file_mode("vendor/module"),
        expected: Some(RepositoryFileMode::Submodule)
    );
    similar_asserts::assert_eq!(
        actual: project.repository_file_mode("actions/setup/action.yaml"),
        expected: None
    );
    similar_asserts::assert_eq!(
        actual: project.repository_file_modes(),
        expected: RepositoryFileModes::RecordedByGit
    );
}

#[test]
fn without_a_working_tree_discovery_walks_the_directory_and_skips_git_internals() {
    for (git, unavailable) in [
        (
            FixedGitListing(Ok(GitWorkingTreeListing::NotInsideWorkingTree)),
            UnavailableRepositoryFileModes::OutsideGitWorkingTree,
        ),
        (
            FixedGitListing(Ok(GitWorkingTreeListing::GitUnavailable)),
            UnavailableRepositoryFileModes::GitUnavailable,
        ),
    ] {
        let project = built(
            discover_directory_selecting(&repository(), &git, Path::new("repo"), &|_| true)
                .unwrap(),
        );
        similar_asserts::assert_eq!(
            actual: project.repository_file_modes(),
            expected: RepositoryFileModes::Unavailable(unavailable)
        );
        similar_asserts::assert_eq!(
            actual: documents(&project),
            expected: [
                workflow("repo/.github/workflows/ci.yml"),
                manifest("repo/action.yml"),
                manifest("repo/actions/setup/action.yaml"),
            ]
        );
        similar_asserts::assert_eq!(actual: project.repository_file_mode("scripts/run.sh"), expected: None);
    }
}

#[test]
fn a_path_selection_leaves_out_the_repository_paths_it_rejects() {
    let project = built(
        discover_directory_selecting(
            &repository(),
            &NoGitRepository,
            Path::new("repo"),
            &|path| !path.starts_with("actions/"),
        )
        .unwrap(),
    );
    similar_asserts::assert_eq!(
        actual: documents(&project),
        expected: [
            workflow("repo/.github/workflows/ci.yml"),
            manifest("repo/action.yml"),
        ]
    );
}

#[test]
fn a_current_directory_root_names_documents_by_their_repository_path() {
    let file_system = InMemoryFileSystem::new().with_file(".github/workflows/ci.yml", "on: push\n");
    let project = built(
        discover_directory_selecting(&file_system, &NoGitRepository, Path::new("."), &|_| true)
            .unwrap(),
    );
    similar_asserts::assert_eq!(actual: documents(&project), expected: [workflow(".github/workflows/ci.yml")]);
}

fn discover_named_files(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    root: &str,
    repository_paths: &[&str],
) -> Result<DiscoveredProject, DiscoveryError> {
    discover_requested_paths(
        file_system,
        git,
        Path::new(root),
        &RequestedPathsInProjectRoot {
            directories: Vec::new(),
            files: repository_paths
                .iter()
                .map(|repository_path| RequestedFileInProjectRoot {
                    location: Path::new(root).join(repository_path),
                    repository_path: (*repository_path).to_owned(),
                })
                .collect(),
        },
        &|_| true,
        &AnalysisCancellation::never_cancelled(),
    )
}

#[test]
fn named_files_take_their_name_and_role_from_their_repository_path() {
    let file_system = InMemoryFileSystem::new()
        .with_file(".github/workflows/ci.yml", "on: push\n")
        .with_file("examples/ci.yml", "on: push\n")
        .with_file("tools/action.yml", "name: tool\n");
    let git = FixedGitListing(Ok(GitWorkingTreeListing::Listed(vec![tracked(
        "tools/run.sh",
        GitFileMode::ExecutableFile,
    )])));
    let discovered = discover_named_files(
        &file_system,
        &git,
        ".",
        &[
            ".github/workflows/ci.yml",
            "examples/ci.yml",
            "tools/action.yml",
            ".github/workflows/ci.yml",
        ],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: discovered
            .document_at(".github/workflows/ci.yml")
            .map(|document| document.kind),
        expected: Some(DocumentKind::Workflow)
    );
    let project = built(discovered);
    similar_asserts::assert_eq!(
        actual: documents(&project),
        expected: [
            workflow(".github/workflows/ci.yml"),
            (
                "examples/ci.yml".to_owned(),
                DocumentKind::Workflow,
                DocumentRole::DeclaredByCaller(DocumentKind::Workflow)
            ),
            manifest("tools/action.yml"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: project.repository_file_mode("tools/run.sh"),
        expected: Some(RepositoryFileMode::ExecutableFile)
    );
    let outside = built(
        discover_named_files(&file_system, &NoGitRepository, ".", &["examples/ci.yml"]).unwrap(),
    );
    similar_asserts::assert_eq!(actual: outside.documents().len(), expected: 1);
    similar_asserts::assert_eq!(actual: outside.repository_file_mode("tools/run.sh"), expected: None);
    similar_asserts::assert_eq!(
        actual: outside.repository_file_modes(),
        expected: RepositoryFileModes::Unavailable(UnavailableRepositoryFileModes::OutsideGitWorkingTree)
    );
}

#[test]
fn discovery_rejects_missing_paths_and_paths_of_the_wrong_kind() {
    let file_system = repository();
    let git = NoGitRepository;
    similar_asserts::assert_eq!(
        actual: discover_directory_selecting(&file_system, &git, Path::new("missing"), &|_| true),
        expected: Err(DiscoveryError::PathNotFound(PathBuf::from("missing")))
    );
    similar_asserts::assert_eq!(
        actual: discover_directory_selecting(&file_system, &git, Path::new("repo/action.yml"), &|_| true),
        expected: Err(DiscoveryError::ExpectedDirectory(PathBuf::from(
            "repo/action.yml"
        )))
    );
    similar_asserts::assert_eq!(
        actual: discover_named_files(&file_system, &git, ".", &["repo"]),
        expected: Err(DiscoveryError::ExpectedFile(PathBuf::from("./repo")))
    );
    similar_asserts::assert_eq!(
        actual: discover_named_files(&file_system, &git, ".", &["repo/missing.yml"]),
        expected: Err(DiscoveryError::PathNotFound(PathBuf::from(
            "./repo/missing.yml"
        )))
    );
}

struct FailingFileSystem {
    inner: InMemoryFileSystem,
    failing_path: PathBuf,
}

impl FailingFileSystem {
    fn failure(&self, path: &Path) -> Result<(), FileSystemError> {
        if path == self.failing_path {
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
        self.failure(path)?;
        self.inner.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.failure(path)?;
        self.inner.read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        self.failure(path)?;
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
        self.failure(path)?;
        self.inner.path_with_symbolic_links_resolved(path)
    }
}

fn permission_denied(path: &str) -> DiscoveryError {
    DiscoveryError::FileSystem(FileSystemError::new(
        Path::new(path),
        FileSystemFailure::Io(io::ErrorKind::PermissionDenied),
    ))
}

#[test]
fn file_system_and_git_failures_stop_discovery() {
    let failing = |path: &str| FailingFileSystem {
        inner: repository(),
        failing_path: PathBuf::from(path),
    };
    let git = NoGitRepository;
    similar_asserts::assert_eq!(
        actual: discover_directory_selecting(&failing("repo"), &git, Path::new("repo"), &|_| true),
        expected: Err(permission_denied("repo"))
    );
    similar_asserts::assert_eq!(
        actual: discover_directory_selecting(&failing("repo/actions"), &git, Path::new("repo"), &|_| true),
        expected: Err(permission_denied("repo/actions"))
    );
    similar_asserts::assert_eq!(
        actual: discover_directory_selecting(
            &failing("repo/action.yml"),
            &git,
            Path::new("repo"),
            &|_| true
        ),
        expected: Err(permission_denied("repo/action.yml"))
    );
    similar_asserts::assert_eq!(
        actual: discover_named_files(&failing("repo/action.yml"), &git, "repo", &["action.yml"]),
        expected: Err(permission_denied("repo/action.yml"))
    );
    let broken_git = FixedGitListing(Err(GitError::OutputIsNotUtf8));
    similar_asserts::assert_eq!(
        actual: discover_directory_selecting(&repository(), &broken_git, Path::new("repo"), &|_| true),
        expected: Err(DiscoveryError::Git(GitError::OutputIsNotUtf8))
    );
    similar_asserts::assert_eq!(
        actual: discover_named_files(&repository(), &broken_git, ".", &[]),
        expected: Err(DiscoveryError::Git(GitError::OutputIsNotUtf8))
    );
}

struct VanishingFileSystem;

impl FileSystem for VanishingFileSystem {
    fn entry_kind(
        &self,
        _path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        Ok(Some(EntryKindAfterFollowingLinks::File))
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        Err(FileSystemError::new(
            path,
            FileSystemFailure::Io(io::ErrorKind::NotFound),
        ))
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        Err(FileSystemError::new(
            path,
            FileSystemFailure::Io(io::ErrorKind::NotFound),
        ))
    }

    fn read_file_bytes(&self, _path: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        Ok(path.to_path_buf())
    }
}

#[test]
fn a_named_file_that_vanishes_before_it_is_read_is_an_error() {
    similar_asserts::assert_eq!(
        actual: discover_named_files(&VanishingFileSystem, &NoGitRepository, ".", &["ci.yml"]),
        expected: Err(DiscoveryError::FileSystem(FileSystemError::new(
            Path::new("./ci.yml"),
            FileSystemFailure::Io(io::ErrorKind::NotFound)
        )))
    );
}

#[test]
fn discovery_errors_name_the_path_and_the_cause() {
    let path = || PathBuf::from("a");
    similar_asserts::assert_eq!(
        actual: [
            DiscoveryError::PathNotFound(path()),
            DiscoveryError::ExpectedDirectory(path()),
            DiscoveryError::ExpectedFile(path()),
            DiscoveryError::PathIsNotUtf8(path()),
        ]
        .map(|error| error.to_string()),
        expected: [
            "a: no such file or directory",
            "a: not a directory",
            "a: not a file",
            "a: the path is not UTF-8",
        ]
    );
}

#[test]
fn a_discovery_error_around_another_error_reads_as_that_error() {
    let file_system = FileSystemError::new(
        Path::new("a"),
        FileSystemFailure::Io(io::ErrorKind::PermissionDenied),
    );
    let git = GitError::OutputIsNotUtf8;
    let project = actionlint_project_model::ProjectBuilderError::TooManySources;
    let cancelled = actionlint_project_model::cancellation::AnalysisCancelled;
    similar_asserts::assert_eq!(
        actual: [
            DiscoveryError::FileSystem(file_system.clone()).to_string(),
            DiscoveryError::Git(git.clone()).to_string(),
            DiscoveryError::Project {
                path: PathBuf::from("a"),
                error: project.clone(),
            }
            .to_string(),
            DiscoveryError::Cancelled(cancelled).to_string(),
        ],
        expected: [
            file_system.to_string(),
            git.to_string(),
            format!("a: {project}"),
            cancelled.to_string(),
        ]
    );
}

fn action_repository() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file(
            "repo/action.yml",
            indoc! {r#"
                name: a
                description: d
                runs: {using: node24, main: dist/index.js, pre: setup.js, post: build.mjs}
            "#},
        )
        .with_file("repo/dist/index.js", "")
        .with_file(
            "repo/actions/container/action.yml",
            indoc! {r#"
                name: c
                description: d
                runs: {using: docker, image: Dockerfile}
            "#},
        )
        .with_file(
            "repo/actions/outside/action.yml",
            indoc! {r#"
                name: o
                description: d
                runs: {using: node24, main: ../../../outside.js}
            "#},
        )
}

fn inspected(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
) -> Result<Project, DiscoveryError> {
    let mut discovered =
        discover_directory_selecting(file_system, &NoGitRepository, Path::new("repo"), &|_| true)?;
    inspect_action_execution_files(&mut discovered, file_system, git);
    Ok(built(discovered))
}

#[test]
fn execution_files_are_present_absent_or_absent_build_output() {
    let git = FixedIgnoreMatches(Ok(GitIgnoreFileMatches::Matched(BTreeSet::from([
        "build.mjs".to_owned(),
        "dist/index.js".to_owned(),
        "elsewhere.js".to_owned(),
    ]))));
    let project = inspected(&action_repository(), &git).unwrap();
    let presence = |path| project.repository_path_presence(path);
    similar_asserts::assert_eq!(actual: presence("dist/index.js"), expected: RepositoryPathPresence::Present);
    similar_asserts::assert_eq!(actual: presence("setup.js"), expected: RepositoryPathPresence::Absent);
    similar_asserts::assert_eq!(
        actual: presence("build.mjs"),
        expected: RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile
    );
    similar_asserts::assert_eq!(
        actual: presence("actions/container/Dockerfile"),
        expected: RepositoryPathPresence::Absent
    );
    similar_asserts::assert_eq!(
        actual: presence("elsewhere.js"),
        expected: RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::NotInspected)
    );
    let manifest = project
        .documents()
        .iter()
        .find(|document| document.source().name() == "repo/actions/container/action.yml")
        .unwrap();
    similar_asserts::assert_eq!(
        actual: project.document_repository_path(manifest.id()),
        expected: Some("actions/container/action.yml")
    );
}

#[test]
fn without_a_working_tree_or_git_absent_execution_files_stay_absent() {
    for matches in [
        GitIgnoreFileMatches::NotInsideWorkingTree,
        GitIgnoreFileMatches::GitUnavailable,
    ] {
        let project = inspected(&action_repository(), &FixedIgnoreMatches(Ok(matches))).unwrap();
        similar_asserts::assert_eq!(
            actual: project.repository_path_presence("build.mjs"),
            expected: RepositoryPathPresence::Absent
        );
    }
}

#[test]
fn git_failures_and_denied_access_leave_execution_files_unknown() {
    let broken_git = FixedIgnoreMatches(Err(GitError::OutputIsNotUtf8));
    let project = inspected(&action_repository(), &broken_git).unwrap();
    similar_asserts::assert_eq!(
        actual: project.repository_path_presence("build.mjs"),
        expected: RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::GitIgnoreCheckFailed {
            detail: GitError::OutputIsNotUtf8.to_string()
        })
    );
    similar_asserts::assert_eq!(
        actual: project.repository_path_presence("dist/index.js"),
        expected: RepositoryPathPresence::Present
    );
    let denied = FailingFileSystem {
        inner: action_repository(),
        failing_path: PathBuf::from("repo/setup.js"),
    };
    let project = inspected(&denied, &NoGitRepository).unwrap();
    similar_asserts::assert_eq!(
        actual: project.repository_path_presence("setup.js"),
        expected: RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::EntryUnreadable {
            detail: permission_denied("repo/setup.js").to_string()
        })
    );
    similar_asserts::assert_eq!(
        actual: project.repository_path_presence("build.mjs"),
        expected: RepositoryPathPresence::Absent
    );
}

#[test]
fn an_execution_file_outside_the_supplied_files_has_unknown_presence() {
    let mut discovered = discover_directory_selecting(
        &action_repository(),
        &NoGitRepository,
        Path::new("repo"),
        &|_| true,
    )
    .unwrap();
    discovered
        .builder_mut()
        .record_repository_file_scope(RepositoryFileScope::SuppliedFilesOnly);
    inspect_action_execution_files(&mut discovered, &action_repository(), &NoGitRepository);
    let project = built(discovered);
    similar_asserts::assert_eq!(
        actual: ["dist/index.js", "setup.js"].map(|path| project.repository_path_presence(path)),
        expected: [
            RepositoryPathPresence::Present,
            RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::OutsideSuppliedFiles),
        ]
    );
}
