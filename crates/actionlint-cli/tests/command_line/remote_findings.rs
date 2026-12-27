use indoc::formatdoc;
use indoc::indoc;

use crate::support::JsonCheckReport;
use crate::support::ScratchTree;
use crate::support::actionlint_in;
use crate::support::file_at_commit;
use crate::support::file_at_named_reference;
use crate::support::finding;
use crate::support::findings_of_json_report;
use crate::support::github_repository;
use crate::support::json_check_report_of;
use crate::support::offline_json_check;
use crate::support::parsed_json;
use crate::support::text;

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
fn check_hides_and_counts_remote_finding_without_run_effect_unless_remote_findings_all() {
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
        let output = offline_json_check(tree.root(), &tree.cache_directory(), arguments);
        assert!(
            parsed_json(&output)["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .all(|finding| finding.get("blocking").is_none())
        );
        json_check_report_of(&output)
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
    tree.write(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "::set-output name=answer::42"
        "#},
    );
    let direct = check(&["--no-config"]);
    similar_asserts::assert_eq!(
        actual: (direct.findings, direct.exit_code),
        expected: (vec![finding(".github/workflows/ci.yml", "deprecated-commands/deprecated-workflow-command", "error")], Some(1)),
    );
}

#[test]
fn check_and_fix_name_flag_showing_hidden_remote_finding_under_verbose() {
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
    let names_flag = |command: &str, arguments: &[&str]| {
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
            names_flag(command, &[]),
            names_flag(command, &["--verbose"]),
            names_flag(command, &["--verbose", "--remote-findings", "all"]),
        ]),
        expected: [[false, true, false], [false, true, false]],
    );
}

#[test]
fn wrong_input_type_between_remote_workflows_blocks_check() {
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
    let files_found_inside: Vec<Vec<&str>> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            diagnostic["found_inside"]
                .as_array()
                .unwrap()
                .iter()
                .map(|location| location["file"].as_str().unwrap())
                .collect()
        })
        .collect();
    let shared_workflow =
        format!("github.com/octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}");
    similar_asserts::assert_eq!(
        actual: (
            findings_of_json_report(&report),
            files_found_inside,
            output.status.code(),
        ),
        expected: (
            vec![finding(
                ".github/workflows/ci.yml",
                "workflow-call/input-value-does-not-match-input-type",
                "error",
            )],
            vec![vec![shared_workflow.as_str()]],
            Some(1),
        ),
    );
}

#[test]
fn cached_action_problem_stands_offline_on_calling_line() {
    let tree = ScratchTree::git_repository_in_target_directory("remote-findings-calling-line");
    tree.write(
        ".github/workflows/ci.yml",
        include_str!("fixtures/problems-inside-cached-actions/calling-workflow.yml"),
    );
    let calls_a_tag =
        include_str!("fixtures/problems-inside-cached-actions/calls-a-tag-action.yml");
    for (repository, text) in [
        (
            "fails",
            include_str!("fixtures/problems-inside-cached-actions/fails-action.yml"),
        ),
        (
            "fails-in-another-mode",
            include_str!(
                "fixtures/problems-inside-cached-actions/fails-in-another-mode-action.yml"
            ),
        ),
        ("calls-a-tag", calls_a_tag),
        (
            "misspells-a-key",
            include_str!("fixtures/problems-inside-cached-actions/misspells-a-key-action.yml"),
        ),
    ] {
        tree.warm_cache_with_file_at_commit(
            &file_at_commit(
                github_repository("octo-org", repository),
                REMOTE_COMMIT,
                "action.yml",
            ),
            text,
        );
    }
    for (owner, repository, git_ref, text) in [
        ("octo-org", "calls-a-tag", "v1", calls_a_tag),
        (
            "dtolnay",
            "rust-toolchain",
            "stable",
            include_str!("fixtures/problems-inside-cached-actions/rust-toolchain-action.yml"),
        ),
    ] {
        tree.warm_cache_with_file_at_named_reference(
            &file_at_named_reference(github_repository(owner, repository), git_ref, "action.yml"),
            text,
        );
    }
    let report = json_check_report_of(&offline_json_check(
        tree.root(),
        &tree.cache_directory(),
        &["--no-config"],
    ));
    let on_calling_line =
        |rule_and_code, severity| finding(".github/workflows/ci.yml", rule_and_code, severity);
    similar_asserts::assert_eq!(
        actual: (report.findings, report.complete, report.exit_code),
        expected: (
            vec![
                on_calling_line("syntax-check/missing-required-key", "error"),
                on_calling_line(
                    "unpinned-reference-inside-called-file/pinned-call-runs-unpinned-action",
                    "warning",
                ),
                on_calling_line(
                    "unpinned-reference-inside-called-file/unpinned-call-runs-unpinned-action",
                    "information",
                ),
                on_calling_line(
                    "misspelled-action-metadata-key/key-one-edit-from-documented-key",
                    "error",
                ),
                on_calling_line(
                    "action-replaceable-by-runner-tool/runner-tool-does-the-same",
                    "information",
                ),
            ],
            false,
            Some(1),
        ),
    );
}
