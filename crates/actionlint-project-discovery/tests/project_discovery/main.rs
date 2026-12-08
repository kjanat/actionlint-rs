use std::io;
use std::path::{Path, PathBuf};

use actionlint_host_interfaces::{
    DirectoryEntry, FileSystem, FileSystemEntryKind, FileSystemError, FileSystemFailure, GitError,
    GitFileMode, GitListedFile, GitRecordedMode, GitRepository, GitWorkingTreeListing,
    InMemoryFileSystem,
};
use actionlint_project_discovery::{
    DiscoveredProject, DiscoveryError, discover_directory, discover_directory_selecting,
    discover_files,
};
use actionlint_project_model::{DocumentKind, DocumentRole, Project, RepositoryFileMode};

struct FixedGitListing(Result<GitWorkingTreeListing, GitError>);

impl GitRepository for FixedGitListing {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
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
    let discovered = discover_directory(&repository(), &git, Path::new("repo")).unwrap();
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
}

#[test]
fn without_a_working_tree_discovery_walks_the_directory_and_skips_git_internals() {
    for git in [
        outside_git(),
        FixedGitListing(Ok(GitWorkingTreeListing::GitUnavailable)),
    ] {
        let project = built(discover_directory(&repository(), &git, Path::new("repo")).unwrap());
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
    let project = built(discover_directory(&file_system, &outside_git(), Path::new(".")).unwrap());
    assert_eq!(documents(&project), [workflow(".github/workflows/ci.yml")]);
}

#[test]
fn named_files_keep_their_names_and_take_their_role_from_their_path() {
    let file_system = InMemoryFileSystem::new()
        .with_file(".github/workflows/ci.yml", "on: push\n")
        .with_file("examples/ci.yml", "on: push\n")
        .with_file("tools/action.yml", "name: tool\n");
    let git = FixedGitListing(Ok(GitWorkingTreeListing::Listed(vec![tracked(
        "tools/run.sh",
        GitFileMode::ExecutableFile,
    )])));
    let files = [
        PathBuf::from("./.github/workflows/ci.yml"),
        PathBuf::from("examples/ci.yml"),
        PathBuf::from("tools/action.yml"),
        PathBuf::from(".github/workflows/ci.yml"),
    ];
    let discovered = discover_files(&file_system, &git, Path::new("."), &files).unwrap();
    assert!(discovered.document_at(".github/workflows/ci.yml").is_some());
    let project = built(discovered);
    assert_eq!(
        documents(&project),
        [
            workflow("./.github/workflows/ci.yml"),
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
        discover_files(
            &file_system,
            &outside_git(),
            Path::new("."),
            &[PathBuf::from("examples/ci.yml")],
        )
        .unwrap(),
    );
    assert_eq!(outside.documents().len(), 1);
    let nested = discover_files(
        &repository(),
        &outside_git(),
        Path::new("./repo"),
        &[PathBuf::from("repo/.github/workflows/ci.yml")],
    )
    .unwrap();
    assert!(nested.document_at(".github/workflows/ci.yml").is_some());
    assert_eq!(
        documents(&built(nested)),
        [workflow("repo/.github/workflows/ci.yml")]
    );
    assert_eq!(outside.repository_file_mode("tools/run.sh"), None);
}

#[test]
fn discovery_rejects_missing_paths_and_paths_of_the_wrong_kind() {
    let file_system = repository();
    let git = outside_git();
    assert_eq!(
        discover_directory(&file_system, &git, Path::new("missing")),
        Err(DiscoveryError::PathNotFound(PathBuf::from("missing")))
    );
    assert_eq!(
        discover_directory(&file_system, &git, Path::new("repo/action.yml")),
        Err(DiscoveryError::ExpectedDirectory(PathBuf::from(
            "repo/action.yml"
        )))
    );
    assert_eq!(
        discover_files(&file_system, &git, Path::new("."), &[PathBuf::from("repo")]),
        Err(DiscoveryError::ExpectedFile(PathBuf::from("repo")))
    );
    assert_eq!(
        discover_files(
            &file_system,
            &git,
            Path::new("."),
            &[PathBuf::from("repo/missing.yml")]
        ),
        Err(DiscoveryError::PathNotFound(PathBuf::from(
            "repo/missing.yml"
        )))
    );
}

#[cfg(unix)]
#[test]
fn a_named_file_path_must_be_utf8() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let path = PathBuf::from(OsStr::from_bytes(b"caf\xe9.yml"));
    assert_eq!(
        discover_files(
            &InMemoryFileSystem::new(),
            &outside_git(),
            Path::new("."),
            std::slice::from_ref(&path)
        ),
        Err(DiscoveryError::PathIsNotUtf8(path))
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
    fn entry_kind(&self, path: &Path) -> Result<Option<FileSystemEntryKind>, FileSystemError> {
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
        discover_directory(&failing("repo"), &git, Path::new("repo")),
        Err(permission_denied("repo"))
    );
    assert_eq!(
        discover_directory(&failing("repo/actions"), &git, Path::new("repo")),
        Err(permission_denied("repo/actions"))
    );
    assert_eq!(
        discover_directory(&failing("repo/action.yml"), &git, Path::new("repo")),
        Err(permission_denied("repo/action.yml"))
    );
    assert_eq!(
        discover_files(
            &failing("repo/action.yml"),
            &git,
            Path::new("."),
            &[PathBuf::from("repo/action.yml")]
        ),
        Err(permission_denied("repo/action.yml"))
    );
    let broken_git = FixedGitListing(Err(GitError::OutputIsNotUtf8));
    assert_eq!(
        discover_directory(&repository(), &broken_git, Path::new("repo")),
        Err(DiscoveryError::Git(GitError::OutputIsNotUtf8))
    );
    assert_eq!(
        discover_files(&repository(), &broken_git, Path::new("."), &[]),
        Err(DiscoveryError::Git(GitError::OutputIsNotUtf8))
    );
}

struct VanishingFileSystem;

impl FileSystem for VanishingFileSystem {
    fn entry_kind(&self, _path: &Path) -> Result<Option<FileSystemEntryKind>, FileSystemError> {
        Ok(Some(FileSystemEntryKind::File))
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
}

#[test]
fn a_named_file_that_vanishes_before_it_is_read_is_an_error() {
    assert_eq!(
        discover_files(
            &VanishingFileSystem,
            &outside_git(),
            Path::new("."),
            &[PathBuf::from("ci.yml")]
        ),
        Err(DiscoveryError::FileSystem(FileSystemError::new(
            Path::new("ci.yml"),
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
