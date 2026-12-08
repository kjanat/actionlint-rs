use std::path::{Path, PathBuf};

use actionlint_analysis_cancellation::AnalysisCancellation;
use actionlint_host_interfaces::{GitFileMode, GitWorkingTreeListing, InMemoryFileSystem};
use actionlint_project_discovery::{
    DiscoveryError, LocatedProjectRoot, RequestedFileInProjectRoot, RequestedPathsInProjectRoot,
    discover_requested_paths, display_path_from_working_directory, lexically_normalized_path,
    locate_project_root,
};
use actionlint_project_model::{DocumentKind, DocumentRole, RepositoryFileMode};

use crate::{FixedGitListing, built, documents, manifest, outside_git, tracked, workflow};

fn located(root: &str, searched_directory_inside_root: &str) -> Option<LocatedProjectRoot> {
    Some(LocatedProjectRoot {
        root: PathBuf::from(root),
        searched_directory_inside_root: searched_directory_inside_root.to_owned(),
    })
}

fn nested_repositories() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("outer/.git/HEAD", "")
        .with_file("outer/.github/workflows/ci.yml", "on: push\n")
        .with_file("outer/inner/.git", "gitdir: ../.git/worktrees/inner\n")
        .with_file("outer/inner/.github/workflows/ci.yml", "on: push\n")
        .with_file("outer/inner/sub/.github/workflows/ci.yml", "on: push\n")
        .with_file("loose/.github/workflows/ci.yml", "on: push\n")
        .with_file("loose/deep/er/notes.md", "# notes\n")
        .with_file("bare/workflow.yml", "on: push\n")
        .with_file("/absolute/repository/.git/HEAD", "")
        .with_file(
            "/absolute/repository/.github/workflows/ci.yml",
            "on: push\n",
        )
}

#[test]
fn the_nearest_directory_with_a_git_entry_or_a_github_directory_marks_the_root() {
    let file_system = nested_repositories();
    let locate =
        |directory: &str| locate_project_root(&file_system, Path::new(directory), None).unwrap();
    assert_eq!(locate("outer"), located("outer", ""));
    assert_eq!(
        locate("./outer/.github/workflows/"),
        located("outer", ".github/workflows")
    );
    assert_eq!(
        locate("outer/inner/sub/.github"),
        located("outer/inner/sub", ".github")
    );
    assert_eq!(locate("outer/inner/sub"), located("outer/inner/sub", ""));
    assert_eq!(locate("outer/inner/src"), located("outer/inner", "src"));
    assert_eq!(
        locate("outer/inner/../.github"),
        located("outer", ".github")
    );
    assert_eq!(
        locate("/absolute/repository/.github/workflows"),
        located("/absolute/repository", ".github/workflows")
    );
    let entry_path =
        |root: Option<LocatedProjectRoot>| root.map(|root| root.repository_path_of_entry("ci.yml"));
    assert_eq!(
        entry_path(locate("outer/.github/workflows")).as_deref(),
        Some(".github/workflows/ci.yml")
    );
    assert_eq!(entry_path(locate("outer")).as_deref(), Some("ci.yml"));
}

#[test]
fn without_a_git_entry_the_nearest_directory_that_holds_github_marks_the_root() {
    let file_system = nested_repositories();
    assert_eq!(
        locate_project_root(&file_system, Path::new("loose/deep/er"), None).unwrap(),
        located("loose", "deep/er")
    );
    assert_eq!(
        locate_project_root(&file_system, Path::new("bare"), None).unwrap(),
        None
    );
    assert_eq!(
        locate_project_root(&file_system, Path::new("/absolute"), None).unwrap(),
        None
    );
}

#[test]
fn a_relative_directory_continues_upward_through_the_current_directory() {
    let file_system = InMemoryFileSystem::new()
        .with_file("../../.git/HEAD", "")
        .with_file("../../actions/setup/action.yml", "name: setup\n");
    let current_directory = Path::new("/home/user/repository/.github/workflows");
    assert_eq!(
        locate_project_root(&file_system, Path::new("."), Some(current_directory)).unwrap(),
        located("../..", ".github/workflows")
    );
    assert_eq!(
        locate_project_root(&file_system, Path::new("../x"), Some(current_directory)).unwrap(),
        located("../..", ".github/x")
    );
    assert_eq!(
        locate_project_root(&file_system, Path::new("."), None).unwrap(),
        None
    );
    assert_eq!(
        locate_project_root(
            &file_system,
            Path::new("."),
            Some(Path::new("relative/directory"))
        )
        .unwrap(),
        None
    );
    assert_eq!(
        locate_project_root(
            &InMemoryFileSystem::new(),
            Path::new("../../../../.."),
            Some(current_directory)
        )
        .unwrap(),
        None
    );
}

#[test]
fn lexical_normalization_drops_current_directories_and_resolves_parents() {
    assert_eq!(lexically_normalized_path(Path::new("")), Path::new("."));
    assert_eq!(
        lexically_normalized_path(Path::new("./a/./b/")),
        Path::new("a/b")
    );
    assert_eq!(
        lexically_normalized_path(Path::new("a/../../b")),
        Path::new("../b")
    );
    assert_eq!(
        lexically_normalized_path(Path::new("/../a")),
        Path::new("/a")
    );
}

#[test]
fn a_requested_directory_contains_itself_and_its_descendants_only() {
    let requested = RequestedPathsInProjectRoot {
        directories: vec![".github/workflows".to_owned()],
        files: Vec::new(),
    };
    assert!(requested.directory_contains(".github/workflows"));
    assert!(requested.directory_contains(".github/workflows/ci.yml"));
    assert!(!requested.directory_contains(".github/workflows-old/ci.yml"));
    assert!(!requested.directory_contains("action.yml"));
    let whole_root = RequestedPathsInProjectRoot {
        directories: vec![String::new()],
        files: Vec::new(),
    };
    assert!(whole_root.directory_contains("actions/setup/action.yml"));
    assert!(!RequestedPathsInProjectRoot::default().directory_contains("action.yml"));
}

fn repository_with_actions() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/workflows/ci.yml", "on: push\n")
        .with_file("repo/.github/workflows/release.yml", "on: push\n")
        .with_file("repo/actions/setup/action.yml", "name: setup\n")
        .with_file("repo/docs/example.yml", "on: push\n")
}

#[test]
fn requested_directories_select_documents_and_roles_come_from_the_root() {
    let project = built(
        discover_requested_paths(
            &repository_with_actions(),
            &outside_git(),
            Path::new("repo"),
            &RequestedPathsInProjectRoot {
                directories: vec![".github/workflows".to_owned()],
                files: vec![RequestedFileInProjectRoot {
                    location: PathBuf::from("repo/docs/example.yml"),
                    repository_path: "docs/example.yml".to_owned(),
                }],
            },
            &|path| path != ".github/workflows/release.yml",
            &AnalysisCancellation::never_cancelled(),
        )
        .unwrap(),
    );
    assert_eq!(
        documents(&project),
        [
            workflow("repo/.github/workflows/ci.yml"),
            (
                "repo/docs/example.yml".to_owned(),
                DocumentKind::Workflow,
                DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
            ),
        ]
    );
}

#[test]
fn requested_files_alone_record_git_modes_and_skip_a_file_given_twice() {
    let git = FixedGitListing(Ok(GitWorkingTreeListing::Listed(vec![tracked(
        "actions/setup/action.yml",
        GitFileMode::ExecutableFile,
    )])));
    let action = RequestedFileInProjectRoot {
        location: PathBuf::from("repo/actions/setup/action.yml"),
        repository_path: "actions/setup/action.yml".to_owned(),
    };
    let project = built(
        discover_requested_paths(
            &repository_with_actions(),
            &git,
            Path::new("repo"),
            &RequestedPathsInProjectRoot {
                directories: Vec::new(),
                files: vec![action.clone(), action],
            },
            &|_| true,
            &AnalysisCancellation::never_cancelled(),
        )
        .unwrap(),
    );
    assert_eq!(
        documents(&project),
        [manifest("repo/actions/setup/action.yml")]
    );
    assert_eq!(
        project.repository_file_mode("actions/setup/action.yml"),
        Some(RepositoryFileMode::ExecutableFile)
    );
}

#[test]
fn a_requested_file_that_is_missing_or_a_directory_fails_discovery() {
    let discover = |location: &str| {
        discover_requested_paths(
            &repository_with_actions(),
            &outside_git(),
            Path::new("repo"),
            &RequestedPathsInProjectRoot {
                directories: Vec::new(),
                files: vec![RequestedFileInProjectRoot {
                    location: PathBuf::from(location),
                    repository_path: location.trim_start_matches("repo/").to_owned(),
                }],
            },
            &|_| true,
            &AnalysisCancellation::never_cancelled(),
        )
        .map(|_| ())
    };
    assert_eq!(
        discover("repo/missing.yml"),
        Err(DiscoveryError::PathNotFound(PathBuf::from(
            "repo/missing.yml"
        )))
    );
    assert_eq!(
        discover("repo/actions"),
        Err(DiscoveryError::ExpectedFile(PathBuf::from("repo/actions")))
    );
}

#[test]
fn a_display_path_is_relative_to_the_working_directory_unless_the_absolute_path_is_shorter() {
    let display = |working_directory: &str, path: &str| {
        display_path_from_working_directory(Path::new(working_directory), Path::new(path))
    };
    assert_eq!(
        display("/home/user/repository", "/home/user/repository"),
        Path::new(".")
    );
    assert_eq!(
        display("/home/user", "/home/user/repository/.github"),
        Path::new("repository/.github")
    );
    assert_eq!(
        display(
            "/home/user/repository/.github/workflows",
            "/home/user/repository"
        ),
        Path::new("../..")
    );
    assert_eq!(
        display("/home/user/repository", "/home/user/other"),
        Path::new("../other")
    );
    assert_eq!(display("/home/user/a/b/c/d", "/x"), Path::new("/x"));
    assert_eq!(
        display("/home/user", "relative/path"),
        Path::new("relative/path")
    );
    assert_eq!(display("relative", "/home/user"), Path::new("/home/user"));
}
