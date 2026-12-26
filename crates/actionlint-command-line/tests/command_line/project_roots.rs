use indoc::indoc;
use std::path::Path;

use crate::command_line_test_support::Finding;
use crate::command_line_test_support::JsonCheckReport;
use crate::command_line_test_support::ScratchTree;
use crate::command_line_test_support::actionlint_in;
use crate::command_line_test_support::finding;
use crate::command_line_test_support::offline_json_check_report;
use crate::command_line_test_support::text;

const WINDOWS_DOCKER_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      windows:
        runs-on: windows-latest
        steps:
          - uses: actions/checkout@v4
          - uses: ./actions/setup
          - uses: docker://alpine:3
"#};

const SETUP_ACTION: &str = indoc! {r#"
    name: Setup
    description: Set up the build
    runs:
      using: composite
      steps:
        - run: echo setup
          shell: bash
"#};

const CONTAINER_ACTION_RUNNER_AS_WARNING: &str = indoc! {r#"
    lint:
      rules:
        correctness:
          container-action-runner: warn
"#};

const DOCKER_ON_WINDOWS: &str = "container-action-runner/container-action-on-runner-without-linux";

fn write_repository_with_windows_docker_workflow(tree: &ScratchTree, relative: &str) {
    tree.write(
        &format!("{relative}/.github/workflows/ci.yml"),
        WINDOWS_DOCKER_WORKFLOW,
    );
    tree.write(
        &format!("{relative}/actions/setup/action.yml"),
        SETUP_ACTION,
    );
}

fn check(tree: &ScratchTree, directory: &Path, paths: &[&str]) -> JsonCheckReport {
    offline_json_check_report(directory, &tree.cache_directory(), paths)
}

fn one_project_of_two_files(findings: Vec<Finding>, exit_code: i32) -> JsonCheckReport {
    JsonCheckReport {
        findings,
        checked_files: 2,
        hidden_remote_findings: 0,
        complete: false,
        exit_code: Some(exit_code),
    }
}

fn docker_on_windows_error_in(file: &str) -> JsonCheckReport {
    one_project_of_two_files(vec![finding(file, DOCKER_ON_WINDOWS, "error")], 1)
}

#[test]
fn the_repository_root_its_workflows_directory_and_the_named_workflow_give_the_same_findings() {
    let tree = ScratchTree::in_target_directory("project-roots-same-findings");
    write_repository_with_windows_docker_workflow(&tree, "repository");
    tree.git_init("repository");
    let repository = tree.path("repository");
    for paths in [
        &[][..],
        &["."][..],
        &[".github/workflows"][..],
        &[".github/workflows/ci.yml"][..],
        &["./.github/workflows/", ".github/workflows/ci.yml"][..],
    ] {
        similar_asserts::assert_eq!(
            actual: check(&tree, &repository, paths),
            expected: docker_on_windows_error_in(".github/workflows/ci.yml"),
            "{paths:?}"
        );
    }
}

#[test]
fn overlapping_spellings_of_one_repository_report_each_finding_once() {
    let tree = ScratchTree::in_target_directory("project-roots-overlapping-spellings");
    write_repository_with_windows_docker_workflow(&tree, "repository");
    tree.write("repository/sub/notes.txt", "notes\n");
    tree.git_init("repository");
    let repository = tree.path("repository");
    let absolute_repository = repository.to_str().unwrap().to_owned();
    let absolute_workflow = format!("{absolute_repository}/.github/workflows/ci.yml");
    for paths in [
        &[".", absolute_workflow.as_str()][..],
        &[".", "./.github/workflows/ci.yml"][..],
        &[".github/workflows/ci.yml", ".github/workflows/ci.yml"][..],
        &["sub/..", ".github//workflows/../workflows/ci.yml"][..],
        &[absolute_repository.as_str(), "."][..],
        &[absolute_workflow.as_str()][..],
    ] {
        similar_asserts::assert_eq!(
            actual: check(&tree, &repository, paths),
            expected: docker_on_windows_error_in(".github/workflows/ci.yml"),
            "{paths:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn two_spellings_of_one_repository_through_a_symbolic_link_are_one_project() {
    let tree = ScratchTree::in_target_directory("project-roots-symbolic-link");
    write_repository_with_windows_docker_workflow(&tree, "repository");
    tree.git_init("repository");
    std::os::unix::fs::symlink(tree.path("repository"), tree.path("link")).unwrap();
    similar_asserts::assert_eq!(
        actual: check(
            &tree,
            tree.root(),
            &["repository", "link/.github/workflows/ci.yml"],
        ),
        expected: docker_on_windows_error_in("repository/.github/workflows/ci.yml"),
    );
    similar_asserts::assert_eq!(
        actual: check(
            &tree,
            &tree.path("repository"),
            &[".", "../link/.github/workflows/ci.yml"],
        ),
        expected: docker_on_windows_error_in(".github/workflows/ci.yml"),
    );
}

#[test]
fn a_named_workflow_checked_from_the_parent_directory_resolves_local_actions_in_its_repository() {
    let tree = ScratchTree::in_target_directory("project-roots-from-the-parent-directory");
    write_repository_with_windows_docker_workflow(&tree, "repository");
    tree.git_init("repository");
    for paths in [
        &["repository/.github/workflows/ci.yml"][..],
        &["repository/.github/workflows"][..],
        &["repository"][..],
    ] {
        similar_asserts::assert_eq!(
            actual: check(&tree, tree.root(), paths),
            expected: docker_on_windows_error_in("repository/.github/workflows/ci.yml"),
            "{paths:?}"
        );
    }
}

#[test]
fn a_named_workflow_checked_from_inside_the_workflows_directory_finds_the_repository_above() {
    let tree = ScratchTree::in_target_directory("project-roots-from-inside-the-repository");
    write_repository_with_windows_docker_workflow(&tree, "repository");
    tree.git_init("repository");
    similar_asserts::assert_eq!(
        actual: check(&tree, &tree.path("repository/.github/workflows"), &["ci.yml"]),
        expected: docker_on_windows_error_in("../../.github/workflows/ci.yml"),
    );
}

#[test]
fn a_named_project_nested_in_a_repository_is_its_own_root() {
    let tree = ScratchTree::in_target_directory("project-roots-nested-project");
    write_repository_with_windows_docker_workflow(&tree, "repository/projects/nested");
    tree.git_init("repository");
    let repository = tree.path("repository");
    for paths in [
        &["projects/nested"][..],
        &["projects/nested/.github/workflows/ci.yml"][..],
    ] {
        similar_asserts::assert_eq!(
            actual: check(&tree, &repository, paths),
            expected: docker_on_windows_error_in("projects/nested/.github/workflows/ci.yml"),
            "{paths:?}"
        );
    }
    similar_asserts::assert_eq!(
        actual: check(&tree, &repository, &["."]),
        expected: JsonCheckReport {
            findings: Vec::new(),
            checked_files: 1,
            hidden_remote_findings: 0,
            complete: true,
            exit_code: Some(0),
        },
    );
}

#[test]
fn two_repositories_in_one_invocation_each_apply_their_own_configuration_file() {
    let tree = ScratchTree::in_target_directory("project-roots-two-repositories");
    write_repository_with_windows_docker_workflow(&tree, "configured");
    tree.write(
        "configured/.github/actionlint.yaml",
        CONTAINER_ACTION_RUNNER_AS_WARNING,
    );
    tree.git_init("configured");
    write_repository_with_windows_docker_workflow(&tree, "unconfigured");
    tree.git_init("unconfigured");
    similar_asserts::assert_eq!(
        actual: check(
            &tree,
            tree.root(),
            &["configured", "unconfigured/.github/workflows/ci.yml"],
        ),
        expected: JsonCheckReport {
            findings: vec![
                finding(
                    "configured/.github/workflows/ci.yml",
                    DOCKER_ON_WINDOWS,
                    "warning",
                ),
                finding(
                    "unconfigured/.github/workflows/ci.yml",
                    DOCKER_ON_WINDOWS,
                    "error",
                ),
            ],
            checked_files: 4,
            hidden_remote_findings: 0,
            complete: false,
            exit_code: Some(1),
        },
    );
}

#[test]
fn a_directory_without_git_uses_the_nearest_directory_that_holds_github_and_its_configuration() {
    let tree = ScratchTree::outside_every_repository("actionlint-project-roots-without-git");
    write_repository_with_windows_docker_workflow(&tree, "repository");
    tree.write(
        "repository/.github/actionlint.yaml",
        CONTAINER_ACTION_RUNNER_AS_WARNING,
    );
    let repository = tree.path("repository");
    for paths in [
        &["."][..],
        &[".github/workflows"][..],
        &[".github/workflows/ci.yml"][..],
    ] {
        similar_asserts::assert_eq!(
            actual: check(&tree, &repository, paths),
            expected: one_project_of_two_files(
                vec![finding(".github/workflows/ci.yml", DOCKER_ON_WINDOWS, "warning")],
                0,
            ),
            "{paths:?}"
        );
    }
    similar_asserts::assert_eq!(
        actual: check(&tree, tree.root(), &["repository/.github/workflows/ci.yml"]),
        expected: one_project_of_two_files(
            vec![finding(
                "repository/.github/workflows/ci.yml",
                DOCKER_ON_WINDOWS,
                "warning",
            )],
            0,
        ),
    );
}

#[test]
fn a_path_outside_every_project_is_checked_in_its_own_directory() {
    let tree = ScratchTree::outside_every_repository("actionlint-project-roots-loose-files");
    tree.write("loose/workflow.yml", WINDOWS_DOCKER_WORKFLOW);
    tree.write("loose/actions/setup/action.yml", SETUP_ACTION);
    similar_asserts::assert_eq!(
        actual: check(&tree, tree.root(), &["loose/workflow.yml"]),
        expected: docker_on_windows_error_in("loose/workflow.yml"),
    );
    similar_asserts::assert_eq!(
        actual: check(&tree, tree.root(), &["loose"]),
        expected: JsonCheckReport {
            findings: Vec::new(),
            checked_files: 1,
            hidden_remote_findings: 0,
            complete: true,
            exit_code: Some(0),
        },
    );
}

#[test]
fn a_missing_path_and_a_file_name_outside_utf8_are_operational_failures() {
    let tree = ScratchTree::in_target_directory("project-roots-unusable-paths");
    write_repository_with_windows_docker_workflow(&tree, "repository");
    tree.git_init("repository");
    let repository = tree.path("repository");
    let check_of_path = |path: &Path| {
        let output = actionlint_in(&repository)
            .args(["check", "--offline", "--cache-directory"])
            .arg(tree.cache_directory())
            .arg(path)
            .output()
            .unwrap();
        (
            text(&output.stdout).to_owned(),
            output.stderr.is_empty(),
            output.status.code(),
        )
    };
    similar_asserts::assert_eq!(
        actual: check_of_path(Path::new("missing.yml")),
        expected: (String::new(), false, Some(2)),
    );
    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let file_name = OsStr::from_bytes(b"\xff.yml");
        std::fs::write(
            repository.join(".github/workflows").join(file_name),
            WINDOWS_DOCKER_WORKFLOW,
        )
        .unwrap();
        similar_asserts::assert_eq!(
            actual: check_of_path(&Path::new(".github/workflows").join(file_name)),
            expected: (String::new(), false, Some(2)),
        );
    }
}
