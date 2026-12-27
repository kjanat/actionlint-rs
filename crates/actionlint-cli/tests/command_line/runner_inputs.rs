use indoc::indoc;
use std::process::Output;

use crate::command_line_test_support::ScratchTree;
use crate::command_line_test_support::actionlint_in;
use crate::command_line_test_support::finding;
use crate::command_line_test_support::json_check_report_of;
use crate::command_line_test_support::offline_json_check;
use crate::command_line_test_support::parsed_json;

const SELF_HOSTED_TPU_WORKFLOW: &str = indoc! {r#"
    on: push
    jobs:
      build:
        runs-on: [self-hosted, linux, tpu]
        steps:
          - run: echo hi
"#};

const RUNNER_SNAPSHOT: &str = indoc! {r#"
    {
      "content": { "runners": [{ "name": "builder", "labels": ["self-hosted", "linux", "gpu"] }] },
      "scope": "octo-org/example",
      "freshness": "fresh",
      "complete": true
    }
"#};

fn repository_with_snapshot(name: &str) -> ScratchTree {
    let tree = ScratchTree::git_repository_in_target_directory(name);
    tree.write(".github/workflows/ci.yml", SELF_HOSTED_TPU_WORKFLOW);
    tree.write("runners.json", RUNNER_SNAPSHOT);
    tree
}

#[test]
fn the_runner_snapshot_flags_report_a_runs_on_that_no_inventory_runner_carries() {
    let tree = repository_with_snapshot("runner-snapshot-flags");
    let report = json_check_report_of(&offline_json_check(
        tree.root(),
        &tree.cache_directory(),
        &[
            "--as-of",
            "2026-12-08",
            "--runner-provider",
            "snapshot",
            "--runner-scope",
            "octo-org/example",
            "--runner-snapshot",
            "runners.json",
        ],
    ));
    similar_asserts::assert_eq!(
        actual: report
            .findings
            .into_iter()
            .filter(|(_, rule_and_code, _)| rule_and_code.starts_with("runner-label/"))
            .collect::<Vec<_>>(),
        expected: [finding(
            ".github/workflows/ci.yml",
            "runner-label/no-runner-matches-inventory",
            "error"
        )],
    );
}

#[test]
fn a_runner_snapshot_of_another_scope_stops_the_check() {
    let tree = repository_with_snapshot("runner-snapshot-of-another-scope");
    let output = offline_json_check(
        tree.root(),
        &tree.cache_directory(),
        &[
            "--runner-provider",
            "snapshot",
            "--runner-scope",
            "octo-org/other",
            "--runner-snapshot",
            "runners.json",
        ],
    );
    let failure = parsed_json(&output);
    similar_asserts::assert_eq!(
        actual: (output.status.code(), failure["code"].as_str()),
        expected: (Some(2), Some("CHECK_FAILED")),
    );
}

const RETIRED_RUNNER_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: [self-hosted, linux, arm]
        steps:
          - run: echo ok
"#};

#[test]
fn a_go_command_line_with_every_runner_flag_checks_the_service_it_names() {
    let tree = ScratchTree::git_repository_in_target_directory("runner-flags-of-go");
    tree.write(".github/workflows/ci.yml", RETIRED_RUNNER_WORKFLOW);
    let runner_support = |service: &[&str]| {
        let arguments: Vec<&str> = [
            "--as-of",
            "2026-12-08",
            "--runner-as-of",
            "2026-12-08",
            "--runner-target",
            "github",
            "--runner-provider",
            "github",
        ]
        .into_iter()
        .chain(service.iter().copied())
        .collect();
        json_check_report_of(&offline_json_check(
            tree.root(),
            &tree.cache_directory(),
            &arguments,
        ))
        .findings
        .into_iter()
        .filter(|(_, rule_and_code, _)| rule_and_code.starts_with("runner-support/"))
        .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [
            runner_support(&["--runner-service", "github.com"]),
            runner_support(&["--runner-service", "ghes", "--runner-service-version", "3.14"]),
        ],
        expected: [
            vec![finding(".github/workflows/ci.yml", "runner-support/unsupported", "warning")],
            Vec::new(),
        ],
    );
}

#[test]
fn a_runner_target_without_a_provider_and_an_invalid_service_stop_the_check() {
    let tree = ScratchTree::git_repository_in_target_directory("runner-flags-that-stop");
    tree.write(".github/workflows/ci.yml", RETIRED_RUNNER_WORKFLOW);
    let failure_code = |arguments: &[&str]| {
        let output = offline_json_check(tree.root(), &tree.cache_directory(), arguments);
        (
            output.status.code(),
            parsed_json(&output)["code"].as_str().map(str::to_owned),
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            failure_code(&["--runner-target", "custom"]),
            failure_code(&["--runner-service", "gitlab"]),
        ],
        expected: [
            (Some(2), Some("CHECK_FAILED".to_owned())),
            (Some(2), Some("INVALID_RUNNER_SERVICE".to_owned())),
        ],
    );
}

const SUPPORTED_NODE_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/setup-node@v4
            with:
              node-version: 24
"#};

const ENFORCED_NOTICE_POLICY: &str = indoc! {r#"
    lint:
      lifecycle:
        policies:
          - id: runtime-notice
            description: Require a notice before support ends.
            match: { subjects: [language-runtimes], events: [support-ends] }
            notifications: [{ starts: { before: 600d }, severity: error }]
"#};

#[test]
fn an_enforced_policy_flag_reports_a_supported_runtime_and_a_missing_policy_stops_check() {
    let tree = ScratchTree::git_repository_in_target_directory("enforced-lifecycle-policy");
    tree.write(".github/workflows/ci.yml", SUPPORTED_NODE_WORKFLOW);
    tree.write("required-policy.yml", ENFORCED_NOTICE_POLICY);
    let runtime_lifecycle = |arguments: &[&str]| {
        let arguments: Vec<&str> = ["--as-of", "2026-12-08"]
            .into_iter()
            .chain(arguments.iter().copied())
            .collect();
        json_check_report_of(&offline_json_check(
            tree.root(),
            &tree.cache_directory(),
            &arguments,
        ))
        .findings
        .into_iter()
        .filter(|(_, rule_and_code, _)| rule_and_code.starts_with("runtime-lifecycle/"))
        .collect::<Vec<_>>()
    };
    let failure = |output: &Output| {
        let failure = parsed_json(output);
        (
            output.status.code(),
            failure["code"].as_str().map(str::to_owned),
            failure["message"].as_str().map(str::to_owned),
        )
    };
    let missing_while_offline = offline_json_check(
        tree.root(),
        &tree.cache_directory(),
        &["--enforce-policy", "missing-policy.yml"],
    );
    let missing_before_the_download = actionlint_in(tree.root())
        .args(["check", "--json", "--enforce-policy", "missing-policy.yml"])
        .output()
        .expect("start the actionlint binary");
    tree.write(
        "remote-file-cache/configs/00a82f3fcfe4887661d2d26fa2b69b97cd5a89ce6dce48a0d891f7911e0c7a19",
        ENFORCED_NOTICE_POLICY,
    );
    let remote_while_offline = offline_json_check(
        tree.root(),
        &tree.cache_directory(),
        &["--enforce-policy", "https://example.com/policy.yml"],
    );
    similar_asserts::assert_eq!(
        actual: (
            runtime_lifecycle(&[]),
            runtime_lifecycle(&["--enforce-policy", "required-policy.yml"]),
            runtime_lifecycle(&["--enforce-policy", "https://example.com/cached-policy.yml"]),
            failure(&missing_while_offline).1,
            failure(&missing_before_the_download).1,
            failure(&remote_while_offline),
        ),
        expected: (
            Vec::new(),
            vec![finding(
                ".github/workflows/ci.yml",
                "runtime-lifecycle/support-ends",
                "error"
            )],
            vec![finding(
                ".github/workflows/ci.yml",
                "runtime-lifecycle/support-ends",
                "error"
            )],
            Some("CHECK_FAILED".to_owned()),
            Some("CHECK_FAILED".to_owned()),
            (
                Some(2),
                Some("CHECK_FAILED".to_owned()),
                Some(
                    "https://example.com/policy.yml is not cached: network access is disabled by --offline"
                        .to_owned()
                ),
            ),
        ),
    );
}
