use indoc::{formatdoc, indoc};

use crate::command_line_test_support::{
    JsonCheckReport, ScratchTree, actionlint_in, file_at_commit, finding, findings_of_json_report,
    github_repository, json_check_report_of, offline_json_check, parsed_json, text,
};

const REMOTE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

const DEPRECATED_COMMAND_ACTION: &str = indoc! {r#"
    name: Deprecated command
    description: Print a deprecated command
    runs:
      using: composite
      steps:
        - run: echo "::set-output name=answer::42"
          shell: bash
"#};

const NUMBER_INPUT_WORKFLOW: &str = indoc! {r#"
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
"#};

fn warm_cache_with_shared_file(tree: &ScratchTree, path: &str, text: &str) {
    tree.warm_cache_with_file_at_commit(
        &file_at_commit(github_repository("octo-org", "shared"), REMOTE_COMMIT, path),
        text,
    );
}

#[test]
fn a_remote_finding_without_run_effect_is_hidden_and_counted_unless_remote_findings_is_all() {
    let tree = ScratchTree::git_repository_in_target_directory("remote-findings-hidden");
    tree.write(
        ".github/workflows/ci.yml",
        &formatdoc! {r#"
            on: push
            permissions: {{}}
            jobs:
              windows:
                runs-on: windows-latest
                steps:
                  - uses: octo-org/shared@{REMOTE_COMMIT}
        "#},
    );
    warm_cache_with_shared_file(&tree, "action.yml", DEPRECATED_COMMAND_ACTION);
    let check = |arguments: &[&str]| {
        json_check_report_of(&offline_json_check(
            tree.root(),
            &tree.cache_directory(),
            arguments,
        ))
    };
    similar_asserts::assert_eq!(
        actual: check(&["--no-config"]),
        expected: JsonCheckReport {
            findings: Vec::new(),
            checked_files: 2,
            hidden_remote_findings: 1,
            complete: true,
            exit_code: Some(0),
        },
    );
    similar_asserts::assert_eq!(
        actual: check(&["--no-config", "--remote-findings", "all"]),
        expected: JsonCheckReport {
            findings: vec![finding(
                &format!("github.com/octo-org/shared/action.yml@{REMOTE_COMMIT}"),
                "deprecated-commands/deprecated-workflow-command",
                "error",
            )],
            checked_files: 2,
            hidden_remote_findings: 0,
            complete: true,
            exit_code: Some(0),
        },
    );
}

#[test]
fn check_and_fix_name_the_flag_that_shows_a_hidden_remote_finding_under_verbose() {
    let tree = ScratchTree::git_repository_in_target_directory("remote-findings-verbose");
    tree.write(
        ".github/workflows/ci.yml",
        &include_str!("fixtures/caller-of-a-remote-action-with-a-hidden-finding-workflow.yml")
            .replace("FULL_COMMIT", REMOTE_COMMIT),
    );
    warm_cache_with_shared_file(
        &tree,
        "action.yml",
        include_str!("fixtures/remote-action-with-a-hidden-finding-action.yml"),
    );
    let names_the_flag = |command: &str, arguments: &[&str]| {
        let output = actionlint_in(tree.root())
            .args([command, "--no-config", "--offline", "--cache-directory"])
            .arg(tree.cache_directory())
            .args(arguments)
            .output()
            .unwrap();
        text(&output.stderr).contains("--remote-findings all")
    };
    similar_asserts::assert_eq!(
        actual: ["check", "fix"].map(|command| [
            names_the_flag(command, &[]),
            names_the_flag(command, &["--verbose"]),
            names_the_flag(command, &["--verbose", "--remote-findings", "all"]),
        ]),
        expected: [[false, true, false], [false, true, false]],
    );
}

#[test]
fn a_wrong_input_type_between_two_remote_workflows_blocks_the_check() {
    let tree = ScratchTree::git_repository_in_target_directory("remote-findings-input-type");
    tree.write(
        ".github/workflows/ci.yml",
        &formatdoc! {r#"
            on: push
            permissions: {{}}
            jobs:
              call:
                uses: octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}
        "#},
    );
    warm_cache_with_shared_file(
        &tree,
        ".github/workflows/caller.yml",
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
    );
    warm_cache_with_shared_file(&tree, ".github/workflows/called.yml", NUMBER_INPUT_WORKFLOW);
    let output = offline_json_check(tree.root(), &tree.cache_directory(), &["--no-config"]);
    let report = parsed_json(&output);
    let files_reported_through: Vec<Vec<&str>> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            diagnostic["reported_through"]
                .as_array()
                .unwrap()
                .iter()
                .map(|location| location["file"].as_str().unwrap())
                .collect()
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: (
            findings_of_json_report(&report),
            files_reported_through,
            output.status.code(),
        ),
        expected: (
            vec![finding(
                &format!("github.com/octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}"),
                "workflow-call/input-value-does-not-match-input-type",
                "error",
            )],
            vec![vec![".github/workflows/ci.yml"]],
            Some(1),
        ),
    );
}
