use indoc::indoc;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod binary_under_test;

use binary_under_test::actionlint_command;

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

const DOCKER_ON_WINDOWS: &str = "9:15: error: \"docker://alpine:3\" is a Docker container action, which runs only on Linux, and runs-on selects a Windows runner [container-action-runner/container-action-on-runner-without-linux]\n";

const ONE_ERROR_IN_TWO_FILES: &str = "Checked 2 files: 1 error, 0 warnings, 0 information\n";

struct ScratchTree {
    directory: PathBuf,
}

impl ScratchTree {
    fn below(parent: &Path, name: &str) -> Self {
        let directory = parent.join(name);
        match fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        fs::create_dir_all(&directory).unwrap();
        Self { directory }
    }

    fn in_target_directory(name: &str) -> Self {
        Self::below(Path::new(env!("CARGO_TARGET_TMPDIR")), name)
    }

    fn outside_every_repository(name: &str) -> Self {
        let tree = Self::below(
            &std::env::temp_dir(),
            &format!("{name}-{}", std::process::id()),
        );
        for ancestor in tree.directory.ancestors() {
            assert!(!ancestor.join(".git").exists(), "{}", ancestor.display());
            assert!(!ancestor.join(".github").exists(), "{}", ancestor.display());
        }
        tree
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.directory.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn repository_with_windows_docker_workflow(&self, relative: &str) {
        self.write(
            &format!("{relative}/.github/workflows/ci.yml"),
            WINDOWS_DOCKER_WORKFLOW,
        );
        self.write(
            &format!("{relative}/actions/setup/action.yml"),
            SETUP_ACTION,
        );
    }

    fn git_init(&self, relative: &str) {
        let initialized = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(self.directory.join(relative))
            .status()
            .unwrap();
        assert!(initialized.success());
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.directory.join(relative)
    }
}

impl Drop for ScratchTree {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.directory).unwrap();
    }
}

fn offline_check_in(directory: &Path, cache: &Path, paths: &[&str]) -> Output {
    actionlint_command()
        .current_dir(directory)
        .args(["check", "--offline", "--cache-directory"])
        .arg(cache)
        .args(["-o", "oneline"])
        .args(paths)
        .env_remove("NO_COLOR")
        .env_remove("ACTIONLINT_CONFIG")
        .stdin(Stdio::null())
        .output()
        .expect("start native CLI")
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn assert_report(output: &Output, stdout: &str, stderr: &str, status: i32) {
    assert_eq!(
        (
            text(&output.stdout),
            text(&output.stderr),
            output.status.code()
        ),
        (stdout, stderr, Some(status))
    );
}

#[test]
fn the_repository_root_its_workflows_directory_and_the_named_workflow_give_the_same_findings() {
    let tree = ScratchTree::in_target_directory("cli-project-roots-same-findings");
    tree.repository_with_windows_docker_workflow("repository");
    tree.git_init("repository");
    let repository = tree.path("repository");
    let cache = tree.path("cache");
    let expected = format!(".github/workflows/ci.yml:{DOCKER_ON_WINDOWS}");
    for paths in [
        &[][..],
        &["."][..],
        &[".github/workflows"][..],
        &[".github/workflows/ci.yml"][..],
        &["./.github/workflows/", ".github/workflows/ci.yml"][..],
    ] {
        let output = offline_check_in(&repository, &cache, paths);
        assert_report(&output, &expected, ONE_ERROR_IN_TWO_FILES, 1);
    }
}

#[test]
fn overlapping_spellings_of_one_repository_report_each_finding_once() {
    let tree = ScratchTree::in_target_directory("cli-project-roots-overlapping-spellings");
    tree.repository_with_windows_docker_workflow("repository");
    tree.write("repository/sub/notes.txt", "notes\n");
    tree.git_init("repository");
    let repository = tree.path("repository");
    let cache = tree.path("cache");
    let absolute_repository = repository.to_str().unwrap().to_owned();
    let absolute_workflow = format!("{absolute_repository}/.github/workflows/ci.yml");
    let expected = format!(".github/workflows/ci.yml:{DOCKER_ON_WINDOWS}");
    for paths in [
        &[".", absolute_workflow.as_str()][..],
        &[".", "./.github/workflows/ci.yml"][..],
        &[".github/workflows/ci.yml", ".github/workflows/ci.yml"][..],
        &["sub/..", ".github//workflows/../workflows/ci.yml"][..],
        &[absolute_repository.as_str(), "."][..],
        &[absolute_workflow.as_str()][..],
    ] {
        let output = offline_check_in(&repository, &cache, paths);
        assert_report(&output, &expected, ONE_ERROR_IN_TWO_FILES, 1);
    }
}

#[cfg(unix)]
#[test]
fn two_spellings_of_one_repository_through_a_symbolic_link_are_one_project() {
    let tree = ScratchTree::in_target_directory("cli-project-roots-symbolic-link");
    tree.repository_with_windows_docker_workflow("repository");
    tree.git_init("repository");
    std::os::unix::fs::symlink(tree.path("repository"), tree.path("link")).unwrap();
    let cache = tree.path("cache");
    let output = offline_check_in(
        &tree.directory,
        &cache,
        &["repository", "link/.github/workflows/ci.yml"],
    );
    assert_report(
        &output,
        &format!("repository/.github/workflows/ci.yml:{DOCKER_ON_WINDOWS}"),
        ONE_ERROR_IN_TWO_FILES,
        1,
    );
    let output = offline_check_in(
        &tree.path("repository"),
        &cache,
        &[".", "../link/.github/workflows/ci.yml"],
    );
    assert_report(
        &output,
        &format!(".github/workflows/ci.yml:{DOCKER_ON_WINDOWS}"),
        ONE_ERROR_IN_TWO_FILES,
        1,
    );
}

#[test]
fn a_named_workflow_checked_from_the_parent_directory_resolves_local_actions_in_its_repository() {
    let tree = ScratchTree::in_target_directory("cli-project-roots-from-the-parent-directory");
    tree.repository_with_windows_docker_workflow("repository");
    tree.git_init("repository");
    let cache = tree.path("cache");
    let expected = format!("repository/.github/workflows/ci.yml:{DOCKER_ON_WINDOWS}");
    for paths in [
        &["repository/.github/workflows/ci.yml"][..],
        &["repository/.github/workflows"][..],
        &["repository"][..],
    ] {
        let output = offline_check_in(&tree.directory, &cache, paths);
        assert_report(&output, &expected, ONE_ERROR_IN_TWO_FILES, 1);
    }
}

#[test]
fn a_named_workflow_checked_from_inside_the_workflows_directory_finds_the_repository_above() {
    let tree = ScratchTree::in_target_directory("cli-project-roots-from-inside-the-repository");
    tree.repository_with_windows_docker_workflow("repository");
    tree.git_init("repository");
    let output = offline_check_in(
        &tree.path("repository/.github/workflows"),
        &tree.path("cache"),
        &["ci.yml"],
    );
    assert_report(
        &output,
        &format!("../../.github/workflows/ci.yml:{DOCKER_ON_WINDOWS}"),
        ONE_ERROR_IN_TWO_FILES,
        1,
    );
}

#[test]
fn a_named_project_nested_in_a_repository_is_its_own_root() {
    let tree = ScratchTree::in_target_directory("cli-project-roots-nested-project");
    tree.repository_with_windows_docker_workflow("repository/projects/nested");
    tree.git_init("repository");
    let repository = tree.path("repository");
    let cache = tree.path("cache");
    let expected = format!("projects/nested/.github/workflows/ci.yml:{DOCKER_ON_WINDOWS}");
    for paths in [
        &["projects/nested"][..],
        &["projects/nested/.github/workflows/ci.yml"][..],
    ] {
        let output = offline_check_in(&repository, &cache, paths);
        assert_report(&output, &expected, ONE_ERROR_IN_TWO_FILES, 1);
    }
    let output = offline_check_in(&repository, &cache, &["."]);
    assert_report(
        &output,
        "",
        "Checked 1 file: 0 errors, 0 warnings, 0 information\n",
        0,
    );
}

#[test]
fn two_repositories_in_one_invocation_each_apply_their_own_configuration_file() {
    let tree = ScratchTree::in_target_directory("cli-project-roots-two-repositories");
    tree.repository_with_windows_docker_workflow("configured");
    tree.write(
        "configured/.github/actionlint.yaml",
        CONTAINER_ACTION_RUNNER_AS_WARNING,
    );
    tree.git_init("configured");
    tree.repository_with_windows_docker_workflow("unconfigured");
    tree.git_init("unconfigured");
    let output = offline_check_in(
        &tree.directory,
        &tree.path("cache"),
        &["configured", "unconfigured/.github/workflows/ci.yml"],
    );
    assert_report(
        &output,
        &format!(
            "configured/.github/workflows/ci.yml:{}unconfigured/.github/workflows/ci.yml:{DOCKER_ON_WINDOWS}",
            DOCKER_ON_WINDOWS.replace(": error: ", ": warning: ")
        ),
        "Checked 4 files: 1 error, 1 warning, 0 information\n",
        1,
    );
}

#[test]
fn a_directory_without_git_uses_the_nearest_directory_that_holds_github_and_its_configuration() {
    let tree = ScratchTree::outside_every_repository("actionlint-cli-project-roots-without-git");
    tree.repository_with_windows_docker_workflow("repository");
    tree.write(
        "repository/.github/actionlint.yaml",
        CONTAINER_ACTION_RUNNER_AS_WARNING,
    );
    let repository = tree.path("repository");
    let cache = tree.path("cache");
    let warning = DOCKER_ON_WINDOWS.replace(": error: ", ": warning: ");
    let one_warning = "Checked 2 files: 0 errors, 1 warning, 0 information\n";
    for paths in [
        &["."][..],
        &[".github/workflows"][..],
        &[".github/workflows/ci.yml"][..],
    ] {
        let output = offline_check_in(&repository, &cache, paths);
        assert_report(
            &output,
            &format!(".github/workflows/ci.yml:{warning}"),
            one_warning,
            0,
        );
    }
    let output = offline_check_in(
        &tree.directory,
        &cache,
        &["repository/.github/workflows/ci.yml"],
    );
    assert_report(
        &output,
        &format!("repository/.github/workflows/ci.yml:{warning}"),
        one_warning,
        0,
    );
}

#[test]
fn a_path_outside_every_project_is_checked_in_its_own_directory() {
    let tree = ScratchTree::outside_every_repository("actionlint-cli-project-roots-loose-files");
    tree.write("loose/workflow.yml", WINDOWS_DOCKER_WORKFLOW);
    tree.write("loose/actions/setup/action.yml", SETUP_ACTION);
    let cache = tree.path("cache");
    let output = offline_check_in(&tree.directory, &cache, &["loose/workflow.yml"]);
    assert_report(
        &output,
        &format!("loose/workflow.yml:{DOCKER_ON_WINDOWS}"),
        ONE_ERROR_IN_TWO_FILES,
        1,
    );
    let output = offline_check_in(&tree.directory, &cache, &["loose"]);
    assert_report(
        &output,
        "",
        "Checked 1 file: 0 errors, 0 warnings, 0 information\n",
        0,
    );
}

#[test]
fn a_missing_path_and_a_file_name_outside_utf8_are_operational_failures() {
    let tree = ScratchTree::in_target_directory("cli-project-roots-unusable-paths");
    tree.repository_with_windows_docker_workflow("repository");
    tree.git_init("repository");
    let repository = tree.path("repository");
    let cache = tree.path("cache");
    let output = offline_check_in(&repository, &cache, &["missing.yml"]);
    assert_report(&output, "", "missing.yml: no such file or directory\n", 2);
    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let file_name = OsStr::from_bytes(b"\xff.yml");
        fs::write(
            repository.join(".github/workflows").join(file_name),
            WINDOWS_DOCKER_WORKFLOW,
        )
        .unwrap();
        let output = actionlint_command()
            .current_dir(&repository)
            .args(["check", "--offline", "--cache-directory"])
            .arg(&cache)
            .arg(Path::new(".github/workflows").join(file_name))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!((text(&output.stdout), output.status.code()), ("", Some(2)));
        assert!(
            output.stderr.ends_with(b".yml: the path is not UTF-8\n"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
