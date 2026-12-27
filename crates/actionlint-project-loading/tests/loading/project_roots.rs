use std::path::Path;
use std::path::PathBuf;

use actionlint_project_loading::host_ports::display_path_from_working_directory;
use actionlint_project_loading::host_ports::lexically_normalized_path;
use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_loading::hosts_without_effects::NoGitRepository;
use actionlint_project_loading::loading::LocatedProjectRoot;
use actionlint_project_loading::loading::RequestedFileInProjectRoot;
use actionlint_project_loading::loading::RequestedPathsInProjectRoot;
use actionlint_project_loading::loading::discover_requested_paths;
use actionlint_project_loading::loading::locate_project_root;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::cancellation::AnalysisCancellation;
use actionlint_workflow_documents::model::DocumentKind;

use crate::built;
use crate::documents;
use crate::workflow;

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
    similar_asserts::assert_eq!(actual: locate("outer"), expected: located("outer", ""));
    similar_asserts::assert_eq!(
        actual: locate("./outer/.github/workflows/"),
        expected: located("outer", ".github/workflows")
    );
    similar_asserts::assert_eq!(
        actual: locate("outer/inner/sub/.github"),
        expected: located("outer/inner/sub", ".github")
    );
    similar_asserts::assert_eq!(actual: locate("outer/inner/sub"), expected: located("outer/inner/sub", ""));
    similar_asserts::assert_eq!(actual: locate("outer/inner/src"), expected: located("outer/inner", "src"));
    similar_asserts::assert_eq!(
        actual: locate("outer/inner/../.github"),
        expected: located("outer", ".github")
    );
    similar_asserts::assert_eq!(
        actual: locate("/absolute/repository/.github/workflows"),
        expected: located("/absolute/repository", ".github/workflows")
    );
    let entry_path =
        |root: Option<LocatedProjectRoot>| root.map(|root| root.repository_path_of_entry("ci.yml"));
    similar_asserts::assert_eq!(
        actual: entry_path(locate("outer/.github/workflows")).as_deref(),
        expected: Some(".github/workflows/ci.yml")
    );
    similar_asserts::assert_eq!(actual: entry_path(locate("outer")).as_deref(), expected: Some("ci.yml"));
}

#[test]
fn without_a_git_entry_the_nearest_directory_that_holds_github_marks_the_root() {
    let file_system = nested_repositories();
    similar_asserts::assert_eq!(
        actual: locate_project_root(&file_system, Path::new("loose/deep/er"), None).unwrap(),
        expected: located("loose", "deep/er")
    );
    similar_asserts::assert_eq!(
        actual: locate_project_root(&file_system, Path::new("bare"), None).unwrap(),
        expected: None
    );
    similar_asserts::assert_eq!(
        actual: locate_project_root(&file_system, Path::new("/absolute"), None).unwrap(),
        expected: None
    );
}

#[test]
fn a_relative_directory_continues_upward_through_the_current_directory() {
    let file_system = InMemoryFileSystem::new()
        .with_file("../../.git/HEAD", "")
        .with_file("../../actions/setup/action.yml", "name: setup\n");
    let current_directory = Path::new("/home/user/repository/.github/workflows");
    similar_asserts::assert_eq!(
        actual: locate_project_root(&file_system, Path::new("."), Some(current_directory)).unwrap(),
        expected: located("../..", ".github/workflows")
    );
    similar_asserts::assert_eq!(
        actual: locate_project_root(&file_system, Path::new("../x"), Some(current_directory)).unwrap(),
        expected: located("../..", ".github/x")
    );
    similar_asserts::assert_eq!(
        actual: locate_project_root(&file_system, Path::new("."), None).unwrap(),
        expected: None
    );
    similar_asserts::assert_eq!(
        actual: locate_project_root(
            &file_system,
            Path::new("."),
            Some(Path::new("relative/directory"))
        )
        .unwrap(),
        expected: None
    );
    similar_asserts::assert_eq!(
        actual: locate_project_root(
            &InMemoryFileSystem::new(),
            Path::new("../../../../.."),
            Some(current_directory)
        )
        .unwrap(),
        expected: None
    );
}

#[test]
fn lexical_normalization_drops_current_directories_and_resolves_parents() {
    similar_asserts::assert_eq!(actual: lexically_normalized_path(Path::new("")), expected: Path::new("."));
    similar_asserts::assert_eq!(
        actual: lexically_normalized_path(Path::new("./a/./b/")),
        expected: Path::new("a/b")
    );
    similar_asserts::assert_eq!(
        actual: lexically_normalized_path(Path::new("a/../../b")),
        expected: Path::new("../b")
    );
    similar_asserts::assert_eq!(
        actual: lexically_normalized_path(Path::new("/../a")),
        expected: Path::new("/a")
    );
}

#[test]
fn a_requested_directory_contains_itself_and_its_descendants_only() {
    let contained = |directories: &[&str], paths: &[&'static str]| -> Vec<(&'static str, bool)> {
        let requested = RequestedPathsInProjectRoot {
            directories: directories.iter().map(|&name| name.to_owned()).collect(),
            files: Vec::new(),
        };
        paths
            .iter()
            .map(|&path| (path, requested.directory_contains(path)))
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: contained(
            &[".github/workflows"],
            &[
                ".github/workflows",
                ".github/workflows/ci.yml",
                ".github/workflows-old/ci.yml",
                "action.yml",
            ]
        ),
        expected: [
            (".github/workflows", true),
            (".github/workflows/ci.yml", true),
            (".github/workflows-old/ci.yml", false),
            ("action.yml", false),
        ]
    );
    similar_asserts::assert_eq!(
        actual: contained(&[""], &["actions/setup/action.yml"]),
        expected: [("actions/setup/action.yml", true)]
    );
    similar_asserts::assert_eq!(
        actual: contained(&[], &["action.yml"]),
        expected: [("action.yml", false)]
    );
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
            &NoGitRepository,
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
    similar_asserts::assert_eq!(
        actual: documents(&project),
        expected: [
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
fn a_display_path_is_relative_to_the_working_directory_unless_the_absolute_path_is_shorter() {
    let display = |working_directory: &str, path: &str| {
        display_path_from_working_directory(Path::new(working_directory), Path::new(path))
    };
    similar_asserts::assert_eq!(
        actual: display("/home/user/repository", "/home/user/repository"),
        expected: Path::new(".")
    );
    similar_asserts::assert_eq!(
        actual: display("/home/user", "/home/user/repository/.github"),
        expected: Path::new("repository/.github")
    );
    similar_asserts::assert_eq!(
        actual: display(
            "/home/user/repository/.github/workflows",
            "/home/user/repository"
        ),
        expected: Path::new("../..")
    );
    similar_asserts::assert_eq!(
        actual: display("/home/user/repository", "/home/user/other"),
        expected: Path::new("../other")
    );
    similar_asserts::assert_eq!(actual: display("/home/user/a/b/c/d", "/x"), expected: Path::new("/x"));
    similar_asserts::assert_eq!(
        actual: display("/home/user", "relative/path"),
        expected: Path::new("relative/path")
    );
    similar_asserts::assert_eq!(actual: display("relative", "/home/user"), expected: Path::new("/home/user"));
}
