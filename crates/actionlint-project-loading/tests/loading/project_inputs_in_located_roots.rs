use std::path::PathBuf;

use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_loading::loading::DiscoveryError;
use actionlint_project_loading::loading::ProjectInput;
use actionlint_project_loading::loading::RequestedFileInProjectRoot;
use actionlint_project_loading::loading::RequestedPathsInProjectRoot;
use actionlint_project_loading::loading::project_inputs_in_located_roots;

use crate::FailingFileSystem;
use crate::permission_denied;

fn requested_file(location: &str, repository_path: &str) -> RequestedFileInProjectRoot {
    RequestedFileInProjectRoot {
        location: PathBuf::from(location),
        repository_path: repository_path.to_owned(),
    }
}

fn input(root: &str, directories: &[&str], files: Vec<RequestedFileInProjectRoot>) -> ProjectInput {
    ProjectInput {
        root: PathBuf::from(root),
        requested: RequestedPathsInProjectRoot {
            directories: directories.iter().map(|&name| name.to_owned()).collect(),
            files,
        },
    }
}

fn repositories() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/actions/setup/action.yml", "name: setup\n")
        .with_file("other/.github/workflows/ci.yml", "on: push\n")
        .with_file("loose/ci.yml", "on: push\n")
}

#[test]
fn paths_in_one_root_are_one_project_and_a_path_without_a_root_is_its_own_directory() {
    let paths = [
        "repo",
        "other/.github/workflows",
        "./repo/actions/../actions/setup/action.yml",
        "loose/ci.yml",
    ]
    .map(PathBuf::from);
    similar_asserts::assert_eq!(
        actual: project_inputs_in_located_roots(&repositories(), &paths),
        expected: Ok(vec![
            input(
                "repo",
                &[""],
                vec![requested_file(
                    "repo/actions/setup/action.yml",
                    "actions/setup/action.yml",
                )],
            ),
            input("other", &[".github/workflows"], Vec::new()),
            input("loose", &[], vec![requested_file("loose/ci.yml", "ci.yml")]),
        ])
    );
}

#[test]
fn without_a_path_the_current_directory_is_the_input() {
    let file_system = InMemoryFileSystem::new().with_file(".github/workflows/ci.yml", "on: push\n");
    similar_asserts::assert_eq!(
        actual: project_inputs_in_located_roots(&file_system, &[]),
        expected: Ok(vec![input(".", &[""], Vec::new())])
    );
}

#[test]
fn a_missing_path_is_named_as_written_and_a_file_system_failure_is_passed_on() {
    similar_asserts::assert_eq!(
        actual: project_inputs_in_located_roots(&repositories(), &[PathBuf::from("./missing")]),
        expected: Err(DiscoveryError::PathNotFound(PathBuf::from("./missing")))
    );
    let denied = FailingFileSystem {
        inner: repositories(),
        failing_path: PathBuf::from("repo"),
    };
    similar_asserts::assert_eq!(
        actual: project_inputs_in_located_roots(&denied, &[PathBuf::from("repo")]),
        expected: Err(permission_denied("repo"))
    );
}
