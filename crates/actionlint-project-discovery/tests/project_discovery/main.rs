use indoc::indoc;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use actionlint_analysis_cancellation::AnalysisCancellation;
use actionlint_host_interfaces::{
    DirectoryEntry, EntryKindAfterFollowingLinks, FileSystem, FileSystemError, FileSystemFailure,
    GitError, GitFileMode, GitIgnoreFileMatches, GitListedFile, GitRecordedMode, GitRepository,
    GitWorkingTreeListing, InMemoryFileSystem,
};
use actionlint_project_discovery::{
    DiscoveredProject, DiscoveryError, RequestedFileInProjectRoot, RequestedPathsInProjectRoot,
    discover_directory_selecting, discover_requested_paths, inspect_action_execution_files,
};
use actionlint_project_model::{
    DocumentKind, DocumentRole, Project, RepositoryFileMode, RepositoryFileModes,
    RepositoryPathPresence, UnavailableRepositoryFileModes, UnknownRepositoryPathPresence,
};

mod discovery_cancellation;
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

fn outside_git() -> FixedGitListing {
    FixedGitListing(Ok(GitWorkingTreeListing::NotInsideWorkingTree))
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
    assert_eq!(discovered.root(), Path::new("repo"));
    assert_eq!(
        discovered
            .document_at("action.yml")
            .map(|document| document.kind),
        Some(DocumentKind::ActionManifest)
    );
    assert!(discovered.document_at("scripts/run.sh").is_none());
    let project = built(discovered);
    assert_eq!(
        documents(&project),
        [
            workflow("repo/.github/workflows/ci.yml"),
            manifest("repo/action.yml"),
            manifest("repo/actions/setup/action.yaml"),
        ]
    );
    assert_eq!(
        project.repository_file_mode("scripts/run.sh"),
        Some(RepositoryFileMode::ExecutableFile)
    );
    assert_eq!(
        project.repository_file_mode("action.yml"),
        Some(RepositoryFileMode::NonExecutableFile)
    );
    assert_eq!(
        project.repository_file_mode("scripts/link"),
        Some(RepositoryFileMode::SymbolicLink)
    );
    assert_eq!(
        project.repository_file_mode("vendor/module"),
        Some(RepositoryFileMode::Submodule)
    );
    assert_eq!(
        project.repository_file_mode("actions/setup/action.yaml"),
        None
    );
    assert_eq!(
        project.repository_file_modes(),
        RepositoryFileModes::RecordedByGit
    );
}

#[test]
fn without_a_working_tree_discovery_walks_the_directory_and_skips_git_internals() {
    for (git, unavailable) in [
        (
            outside_git(),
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
        assert_eq!(
            project.repository_file_modes(),
            RepositoryFileModes::Unavailable(unavailable)
        );
        assert_eq!(
            documents(&project),
            [
                workflow("repo/.github/workflows/ci.yml"),
                manifest("repo/action.yml"),
                manifest("repo/actions/setup/action.yaml"),
            ]
        );
        assert_eq!(project.repository_file_mode("scripts/run.sh"), None);
    }
}

#[test]
fn a_path_selection_leaves_out_the_repository_paths_it_rejects() {
    let project = built(
        discover_directory_selecting(&repository(), &outside_git(), Path::new("repo"), &|path| {
            !path.starts_with("actions/")
        })
        .unwrap(),
    );
    assert_eq!(
        documents(&project),
        [
            workflow("repo/.github/workflows/ci.yml"),
            manifest("repo/action.yml"),
        ]
    );
}

#[test]
fn a_current_directory_root_names_documents_by_their_repository_path() {
    let file_system = InMemoryFileSystem::new().with_file(".github/workflows/ci.yml", "on: push\n");
    let project = built(
        discover_directory_selecting(&file_system, &outside_git(), Path::new("."), &|_| true)
            .unwrap(),
    );
    assert_eq!(documents(&project), [workflow(".github/workflows/ci.yml")]);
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
    assert!(discovered.document_at(".github/workflows/ci.yml").is_some());
    let project = built(discovered);
    assert_eq!(
        documents(&project),
        [
            workflow(".github/workflows/ci.yml"),
            (
                "examples/ci.yml".to_owned(),
                DocumentKind::Workflow,
                DocumentRole::DeclaredByCaller(DocumentKind::Workflow)
            ),
            manifest("tools/action.yml"),
        ]
    );
    assert_eq!(
        project.repository_file_mode("tools/run.sh"),
        Some(RepositoryFileMode::ExecutableFile)
    );
    let outside = built(
        discover_named_files(&file_system, &outside_git(), ".", &["examples/ci.yml"]).unwrap(),
    );
    assert_eq!(outside.documents().len(), 1);
    assert_eq!(outside.repository_file_mode("tools/run.sh"), None);
    assert_eq!(
        outside.repository_file_modes(),
        RepositoryFileModes::Unavailable(UnavailableRepositoryFileModes::OutsideGitWorkingTree)
    );
}

#[test]
fn discovery_rejects_missing_paths_and_paths_of_the_wrong_kind() {
    let file_system = repository();
    let git = outside_git();
    assert_eq!(
        discover_directory_selecting(&file_system, &git, Path::new("missing"), &|_| true),
        Err(DiscoveryError::PathNotFound(PathBuf::from("missing")))
    );
    assert_eq!(
        discover_directory_selecting(&file_system, &git, Path::new("repo/action.yml"), &|_| true),
        Err(DiscoveryError::ExpectedDirectory(PathBuf::from(
            "repo/action.yml"
        )))
    );
    assert_eq!(
        discover_named_files(&file_system, &git, ".", &["repo"]),
        Err(DiscoveryError::ExpectedFile(PathBuf::from("./repo")))
    );
    assert_eq!(
        discover_named_files(&file_system, &git, ".", &["repo/missing.yml"]),
        Err(DiscoveryError::PathNotFound(PathBuf::from(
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
    let git = outside_git();
    assert_eq!(
        discover_directory_selecting(&failing("repo"), &git, Path::new("repo"), &|_| true),
        Err(permission_denied("repo"))
    );
    assert_eq!(
        discover_directory_selecting(&failing("repo/actions"), &git, Path::new("repo"), &|_| true),
        Err(permission_denied("repo/actions"))
    );
    assert_eq!(
        discover_directory_selecting(
            &failing("repo/action.yml"),
            &git,
            Path::new("repo"),
            &|_| true
        ),
        Err(permission_denied("repo/action.yml"))
    );
    assert_eq!(
        discover_named_files(&failing("repo/action.yml"), &git, "repo", &["action.yml"]),
        Err(permission_denied("repo/action.yml"))
    );
    let broken_git = FixedGitListing(Err(GitError::OutputIsNotUtf8));
    assert_eq!(
        discover_directory_selecting(&repository(), &broken_git, Path::new("repo"), &|_| true),
        Err(DiscoveryError::Git(GitError::OutputIsNotUtf8))
    );
    assert_eq!(
        discover_named_files(&repository(), &broken_git, ".", &[]),
        Err(DiscoveryError::Git(GitError::OutputIsNotUtf8))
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

    fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        Ok(path.to_path_buf())
    }
}

#[test]
fn a_named_file_that_vanishes_before_it_is_read_is_an_error() {
    assert_eq!(
        discover_named_files(&VanishingFileSystem, &outside_git(), ".", &["ci.yml"]),
        Err(DiscoveryError::FileSystem(FileSystemError::new(
            Path::new("./ci.yml"),
            FileSystemFailure::Io(io::ErrorKind::NotFound)
        )))
    );
}

#[test]
fn discovery_errors_name_the_path_and_the_cause() {
    assert_eq!(
        DiscoveryError::PathNotFound(PathBuf::from("a")).to_string(),
        "a: no such file or directory"
    );
    assert_eq!(
        DiscoveryError::ExpectedDirectory(PathBuf::from("a")).to_string(),
        "a: not a directory"
    );
    assert_eq!(
        DiscoveryError::ExpectedFile(PathBuf::from("a")).to_string(),
        "a: not a file"
    );
    assert_eq!(
        DiscoveryError::PathIsNotUtf8(PathBuf::from("a")).to_string(),
        "a: the path is not UTF-8"
    );
    assert_eq!(permission_denied("a").to_string(), "a: permission denied");
    assert_eq!(
        DiscoveryError::Git(GitError::OutputIsNotUtf8).to_string(),
        "git printed a path that is not UTF-8"
    );
    assert_eq!(
        DiscoveryError::Project {
            path: PathBuf::from("a"),
            error: actionlint_project_model::ProjectBuilderError::TooManySources,
        }
        .to_string(),
        "a: the project has more sources than u32 ids"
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
        discover_directory_selecting(file_system, &outside_git(), Path::new("repo"), &|_| true)?;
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
    assert_eq!(presence("dist/index.js"), RepositoryPathPresence::Present);
    assert_eq!(presence("setup.js"), RepositoryPathPresence::Absent);
    assert_eq!(
        presence("build.mjs"),
        RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile
    );
    assert_eq!(
        presence("actions/container/Dockerfile"),
        RepositoryPathPresence::Absent
    );
    assert_eq!(
        presence("elsewhere.js"),
        RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::NotInspected)
    );
    let manifest = project
        .documents()
        .iter()
        .find(|document| document.source().name() == "repo/actions/container/action.yml")
        .unwrap();
    assert_eq!(
        project.document_repository_path(manifest.id()),
        Some("actions/container/action.yml")
    );
}

#[test]
fn without_a_working_tree_or_git_absent_execution_files_stay_absent() {
    for matches in [
        GitIgnoreFileMatches::NotInsideWorkingTree,
        GitIgnoreFileMatches::GitUnavailable,
    ] {
        let project = inspected(&action_repository(), &FixedIgnoreMatches(Ok(matches))).unwrap();
        assert_eq!(
            project.repository_path_presence("build.mjs"),
            RepositoryPathPresence::Absent
        );
    }
}

#[test]
fn git_failures_and_denied_access_leave_execution_files_unknown() {
    let broken_git = FixedIgnoreMatches(Err(GitError::OutputIsNotUtf8));
    let project = inspected(&action_repository(), &broken_git).unwrap();
    assert_eq!(
        project.repository_path_presence("build.mjs"),
        RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::GitIgnoreCheckFailed {
            detail: GitError::OutputIsNotUtf8.to_string()
        })
    );
    assert_eq!(
        project.repository_path_presence("dist/index.js"),
        RepositoryPathPresence::Present
    );
    let denied = FailingFileSystem {
        inner: action_repository(),
        failing_path: PathBuf::from("repo/setup.js"),
    };
    let project = inspected(&denied, &outside_git()).unwrap();
    assert_eq!(
        project.repository_path_presence("setup.js"),
        RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::EntryUnreadable {
            detail: permission_denied("repo/setup.js").to_string()
        })
    );
    assert_eq!(
        project.repository_path_presence("build.mjs"),
        RepositoryPathPresence::Absent
    );
}

struct UnreadableEntryFileSystem {
    inner: InMemoryFileSystem,
    unreadable_path: PathBuf,
}

impl FileSystem for UnreadableEntryFileSystem {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        if path == self.unreadable_path {
            return Err(FileSystemError::new(
                path,
                FileSystemFailure::Io(io::ErrorKind::NotADirectory),
            ));
        }
        self.inner.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.inner.read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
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
fn an_execution_file_that_cannot_be_inspected_has_unknown_presence() {
    let file_system = UnreadableEntryFileSystem {
        inner: action_repository(),
        unreadable_path: PathBuf::from("repo/setup.js"),
    };
    let project = inspected(&file_system, &outside_git()).unwrap();
    assert_eq!(
        project.repository_path_presence("setup.js"),
        RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::EntryUnreadable {
            detail: FileSystemError::new(
                Path::new("repo/setup.js"),
                FileSystemFailure::Io(io::ErrorKind::NotADirectory)
            )
            .to_string()
        })
    );
    assert_eq!(
        project.repository_path_presence("build.mjs"),
        RepositoryPathPresence::Absent
    );
}
