use actionlint_builtin_rules::builtin_rule_enablement;
use actionlint_diagnostic::RuleId;
use actionlint_suppression_policy::RuleState;

use crate::common::{ProjectFixture, findings, texts, workflow_findings};

const LOCAL_JOB: &str = "    runs-on: ubuntu-latest\n    steps: [{run: echo ok}]\n";
const CALLING_JOB: &str = "    uses: example/repo/.github/workflows/build.yml@main\n";

#[test]
fn missing_permissions_follows_the_go_cases() {
    let jobs_without_permissions = |trigger: &str, permissions: &str, jobs: &str| -> Vec<String> {
        workflow_findings(
            &format!("{trigger}{permissions}jobs:\n{jobs}"),
            "missing-permissions",
        )
        .into_iter()
        .map(|finding| finding.text)
        .collect()
    };
    let build = format!("  build:\n{LOCAL_JOB}");
    let none: [&str; 0] = [];
    assert_eq!(
        jobs_without_permissions("on: push\n", "", &build),
        ["build"]
    );
    assert_eq!(
        jobs_without_permissions("on: [push, pull_request]\n", "", &build),
        ["build"]
    );
    for permissions in [
        "permissions: {}\n",
        "permissions: read-all\n",
        "permissions: write-all\n",
        "permissions: {contents: read}\n",
    ] {
        assert_eq!(
            jobs_without_permissions("on: push\n", permissions, &build),
            none
        );
        let job = format!("  build:\n    {permissions}{LOCAL_JOB}");
        assert_eq!(jobs_without_permissions("on: push\n", "", &job), none);
    }
    assert_eq!(
        jobs_without_permissions(
            "on: push\n",
            "",
            &format!("  covered:\n    permissions: {{}}\n{LOCAL_JOB}  uncovered:\n{LOCAL_JOB}")
        ),
        ["uncovered"]
    );
    assert_eq!(
        jobs_without_permissions(
            "on: push\n",
            "",
            &format!("  first:\n{LOCAL_JOB}  second:\n{LOCAL_JOB}")
        ),
        ["first", "second"]
    );
    assert_eq!(
        jobs_without_permissions("on: workflow_call\n", "", &build),
        none
    );
    assert_eq!(
        jobs_without_permissions("on: {workflow_call: {}}\n", "", &build),
        none
    );
    assert_eq!(
        jobs_without_permissions("on: [workflow_call, push]\n", "", &build),
        ["build"]
    );
    assert_eq!(
        jobs_without_permissions("on: workflow_dispatch\n", "", &build),
        ["build"]
    );
    assert_eq!(
        jobs_without_permissions("on: push\n", "", &format!("  build:\n{CALLING_JOB}")),
        ["build"]
    );
    assert_eq!(
        jobs_without_permissions(
            "on: push\n",
            "",
            &format!("  build:\n    permissions: {{}}\n{CALLING_JOB}")
        ),
        none
    );
    assert_eq!(jobs_without_permissions("on: {}\n", "", &build), none);
    let message =
        &workflow_findings(&format!("on: push\njobs:\n{build}"), "missing-permissions")[0].message;
    assert_eq!(
        message,
        "job \"build\" does not declare token permissions, so the token gets the repository default; add permissions to this job or the workflow, or use permissions: {} to grant none"
    );
}

#[test]
fn duplicate_workflow_name_reports_each_workflow_that_shares_a_name() {
    let mut fixture = ProjectFixture::new();
    let body =
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps: [{run: echo ok}]\n";
    fixture.workflow(
        ".github/workflows/checked.yml",
        &format!("name: Publish packages\n{body}"),
    );
    fixture.workflow(
        ".github/workflows/release-go.yml",
        &format!("name: Publish packages\n{body}"),
    );
    fixture.workflow(
        ".github/workflows/publish-crates.yml",
        &format!("name: publish packages\n{body}"),
    );
    fixture.workflow(
        ".github/workflows/bench.yml",
        &format!("name: Bench\n{body}"),
    );
    fixture.workflow(
        ".github/workflows/expression.yml",
        &format!("name: ${{{{ 'Bench' }}}}\n{body}"),
    );
    fixture.workflow(".github/workflows/unnamed.yml", body);
    fixture.manifest(
        "action.yml",
        "name: Bench\ndescription: d\nruns:\n  using: composite\n  steps: []\n",
    );
    let findings = findings(&fixture.build(), "duplicate-workflow-name");
    assert_eq!(
        texts(&findings),
        [
            (
                ".github/workflows/checked.yml",
                "workflow-name-used-twice",
                "Publish packages"
            ),
            (
                ".github/workflows/release-go.yml",
                "workflow-name-used-twice",
                "Publish packages"
            ),
            (
                ".github/workflows/publish-crates.yml",
                "workflow-name-used-twice",
                "publish packages"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "workflow name \"Publish packages\" is also used by \".github/workflows/publish-crates.yml\" (as \"publish packages\"), \".github/workflows/release-go.yml\", and the Actions tab and workflow_run filters cannot tell these workflows apart; give each workflow its own name"
    );
}

#[test]
fn job_timeout_reports_step_running_jobs_without_timeout() {
    let findings = workflow_findings(
        &format!(
            "on: push\njobs:\n  missing:\n{LOCAL_JOB}  set:\n    timeout-minutes: 10\n{LOCAL_JOB}  dynamic:\n    timeout-minutes: ${{{{ inputs.minutes }}}}\n{LOCAL_JOB}  call:\n{CALLING_JOB}"
        ),
        "job-timeout",
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "job-without-timeout", "missing")]
    );
    assert_eq!(
        findings[0].message,
        "job \"missing\" sets no timeout-minutes, so a hung step keeps the runner for 360 minutes; set timeout-minutes on the job"
    );
}

#[test]
fn step_name_width_follows_the_go_cases() {
    let columns = |name_line: &str| -> Vec<String> {
        workflow_findings(
            &format!(
                "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - {name_line}\n        run: echo ok\n"
            ),
            "step-name-truncated-in-job-log",
        )
        .into_iter()
        .map(|finding| finding.message)
        .collect()
    };
    let wide = |columns: usize| {
        vec![format!(
            "step name is {columns} columns wide, and the job log page ends names wider than 73 columns with an ellipsis; shorten the name"
        )]
    };
    let none: Vec<String> = Vec::new();
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    assert_eq!(columns(&format!("name: {}", "a".repeat(73))), none);
    assert_eq!(columns(&format!("name: {}", "a".repeat(74))), wide(74));
    assert_eq!(columns(&format!("name: {}", "構".repeat(37))), wide(74));
    assert_eq!(columns(&format!("name: {}", "構".repeat(36))), none);
    assert_eq!(columns(&format!("name: {}{family}", "a".repeat(71))), none);
    assert_eq!(columns(&format!("name: {}", "e\u{301}".repeat(73))), none);
    assert_eq!(
        columns(&format!("name: \"{}  \\n\\t b\"", "a".repeat(71))),
        none
    );
    assert_eq!(
        columns(&format!("name: \"{}  \\n b\"", "a".repeat(72))),
        wide(74)
    );
    assert_eq!(
        columns(&format!("name: {} ${{{{ matrix.os }}}}", "a".repeat(74))),
        none
    );
    assert_eq!(columns("id: build"), none);
}

#[test]
fn step_name_width_reports_job_steps_and_composite_steps() {
    let long = "a".repeat(74);
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        &format!(
            "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - name: {long}\n        run: echo ok\n"
        ),
    );
    fixture.manifest(
        "action.yml",
        &format!(
            "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - name: {long}\n      run: echo ok\n      shell: bash\n"
        ),
    );
    let findings = findings(&fixture.build(), "step-name-truncated-in-job-log");
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "step-name-wider-than-job-log-line",
                long.as_str()
            ),
            (
                "action.yml",
                "step-name-wider-than-job-log-line",
                long.as_str()
            ),
        ]
    );
}

#[test]
fn cache_call_unrestricted_reports_calls_on_low_trust_triggers() {
    let call = |trigger: &str, settings: &str| -> Vec<String> {
        workflow_findings(
            &format!(
                "on: {trigger}\n{settings}jobs:\n  z_first:\n    uses: example/repo/.github/workflows/build.yml@v1\n  a_second:\n    uses: ./.github/workflows/local.yml\n  guarded:\n    if: github.event_name == 'push'\n    uses: ./.github/workflows/local.yml\n  limited:\n    cache-mode: read\n    uses: ./.github/workflows/local.yml\n"
            ),
            "cache-call-unrestricted",
        )
        .into_iter()
        .map(|finding| finding.text)
        .collect()
    };
    assert_eq!(
        call("pull_request_target", ""),
        [
            "example/repo/.github/workflows/build.yml@v1",
            "./.github/workflows/local.yml"
        ]
    );
    let none: [&str; 0] = [];
    assert_eq!(call("pull_request_target", "cache-mode: none\n"), none);
    assert_eq!(call("[push, pull_request]", ""), none);
    let findings = workflow_findings(
        "on: [issue_comment, push]\njobs:\n  call:\n    uses: ./.github/workflows/local.yml\n",
        "cache-call-unrestricted",
    );
    assert_eq!(
        findings[0].message,
        "the call of \"./.github/workflows/local.yml\" sets no cache-mode, and the low-trust \"issue_comment\" event starts this workflow, so the called workflow can request cache writes; set cache-mode: read or cache-mode: none on this job or the workflow"
    );
}

#[test]
fn the_default_enablement_follows_the_go_defaults() {
    let enablement = builtin_rule_enablement().unwrap();
    let state = |rule: &str| enablement.state_of(&RuleId::new(rule).unwrap());
    for rule in [
        "unpinned-reference",
        "job-timeout",
        "step-name-truncated-in-job-log",
    ] {
        assert_eq!(state(rule), RuleState::Disabled, "{rule}");
    }
    for rule in [
        "missing-permissions",
        "duplicate-workflow-name",
        "cache-call-unrestricted",
        "script-injection",
        "parallel-steps",
    ] {
        assert_eq!(state(rule), RuleState::Enabled, "{rule}");
    }
}
