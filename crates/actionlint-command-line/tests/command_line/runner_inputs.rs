use indoc::indoc;

use crate::command_line_test_support::{
    ScratchTree, finding, json_check_report_of, offline_json_check, parsed_json,
};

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
