use actionlint_builtin_rules::builtin_rule_enablement;
use actionlint_diagnostic::RuleId;
use actionlint_suppression_policy::RuleState;
use indoc::{formatdoc, indoc};

use crate::common::{ProjectFixture, findings, texts, workflow_findings};

const LOCAL_JOB: &str = concat!(
    "    runs-on: ubuntu-latest\n",
    "    steps: [{run: echo ok}]\n",
);
const CALLING_JOB: &str = "    uses: example/repo/.github/workflows/build.yml@main\n";

#[test]
fn missing_permissions_follows_the_go_cases() {
    let jobs_without_permissions = |trigger: &str, permissions: &str, jobs: &str| -> Vec<String> {
        workflow_findings(
            &formatdoc!(
                r#"
                {trigger}{permissions}jobs:
                {jobs}"#
            ),
            "missing-permissions",
        )
        .into_iter()
        .map(|finding| finding.text)
        .collect()
    };
    let build = formatdoc!(
        r#"
          build:
        {LOCAL_JOB}"#
    );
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
            &formatdoc!(
                r#"
                  covered:
                    permissions: {{}}
                {LOCAL_JOB}  uncovered:
                {LOCAL_JOB}"#
            )
        ),
        ["uncovered"]
    );
    assert_eq!(
        jobs_without_permissions(
            "on: push\n",
            "",
            &formatdoc!(
                r#"
                  first:
                {LOCAL_JOB}  second:
                {LOCAL_JOB}"#
            )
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
        jobs_without_permissions(
            "on: push\n",
            "",
            &formatdoc!(
                r#"
              build:
            {CALLING_JOB}"#
            )
        ),
        ["build"]
    );
    assert_eq!(
        jobs_without_permissions(
            "on: push\n",
            "",
            &formatdoc!(
                r#"
                  build:
                    permissions: {{}}
                {CALLING_JOB}"#
            )
        ),
        none
    );
    assert_eq!(jobs_without_permissions("on: {}\n", "", &build), none);
    let finding = workflow_findings(
        &formatdoc!(
            r#"
            on: push
            jobs:
            {build}"#
        ),
        "missing-permissions",
    )
    .remove(0);
    assert_eq!(
        finding.message,
        "job \"build\" does not declare token permissions, so the token gets the repository default"
    );
    assert_eq!(
        finding.help.as_deref(),
        Some("add permissions to this job or the workflow, or use permissions: {} to grant none")
    );
}

#[test]
fn duplicate_workflow_name_reports_each_workflow_that_shares_a_name() {
    let mut fixture = ProjectFixture::new();
    let body = indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
        "#};
    fixture.workflow(
        ".github/workflows/checked.yml",
        &formatdoc!(
            r#"
            name: Publish packages
            {body}"#
        ),
    );
    fixture.workflow(
        ".github/workflows/release-go.yml",
        &formatdoc!(
            r#"
            name: Publish packages
            {body}"#
        ),
    );
    fixture.workflow(
        ".github/workflows/publish-crates.yml",
        &formatdoc!(
            r#"
            name: publish packages
            {body}"#
        ),
    );
    fixture.workflow(
        ".github/workflows/bench.yml",
        &formatdoc!(
            r#"
            name: Bench
            {body}"#
        ),
    );
    fixture.workflow(
        ".github/workflows/expression.yml",
        &formatdoc!(
            r#"
            name: ${{{{ 'Bench' }}}}
            {body}"#
        ),
    );
    fixture.workflow(".github/workflows/unnamed.yml", body);
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: Bench
            description: d
            runs:
              using: composite
              steps: []
        "#},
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
        "workflow name \"Publish packages\" is also used by \".github/workflows/publish-crates.yml\" (as \"publish packages\"), \".github/workflows/release-go.yml\", and the Actions tab and workflow_run filters cannot tell these workflows apart"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("give each workflow its own name")
    );
}

#[test]
fn job_timeout_reports_step_running_jobs_without_timeout() {
    let findings = workflow_findings(
        &formatdoc!(
            r#"
                on: push
                jobs:
                  missing:
                {LOCAL_JOB}  set:
                    timeout-minutes: 10
                {LOCAL_JOB}  dynamic:
                    timeout-minutes: ${{{{ inputs.minutes }}}}
                {LOCAL_JOB}  call:
                {CALLING_JOB}"#
        ),
        "job-timeout",
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "job-without-timeout", "missing")]
    );
    assert_eq!(
        findings[0].message,
        "job \"missing\" sets no timeout-minutes, so a hung step keeps the runner for 360 minutes"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("set timeout-minutes on the job")
    );
}

#[test]
fn step_name_width_follows_the_go_cases() {
    let columns = |name_line: &str| -> Vec<(String, Option<String>)> {
        workflow_findings(
            &formatdoc!(
                r#"
                    on: push
                    jobs:
                      build:
                        runs-on: ubuntu-latest
                        steps:
                          - {name_line}
                            run: echo ok
                "#
            ),
            "step-name-truncated-in-job-log",
        )
        .into_iter()
        .map(|finding| (finding.message, finding.help))
        .collect()
    };
    let wide = |columns: usize| {
        vec![(
            format!(
                "step name is {columns} columns wide, and the job log page ends names wider than 73 columns with an ellipsis"
            ),
            Some("shorten the name".to_owned()),
        )]
    };
    let none: Vec<(String, Option<String>)> = Vec::new();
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
        &formatdoc!(
            r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - name: {long}
                        run: echo ok
            "#
        ),
    );
    fixture.manifest(
        "action.yml",
        &formatdoc!(
            r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - name: {long}
                      run: echo ok
                      shell: bash
            "#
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
            &formatdoc!(
                r#"
                    on: {trigger}
                    {settings}jobs:
                      z_first:
                        uses: example/repo/.github/workflows/build.yml@v1
                      a_second:
                        uses: ./.github/workflows/local.yml
                      guarded:
                        if: github.event_name == 'push'
                        uses: ./.github/workflows/local.yml
                      limited:
                        cache-mode: read
                        uses: ./.github/workflows/local.yml
                "#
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
        indoc! {r#"
            on: [issue_comment, push]
            jobs:
              call:
                uses: ./.github/workflows/local.yml
        "#},
        "cache-call-unrestricted",
    );
    assert_eq!(
        findings[0].message,
        "the call of \"./.github/workflows/local.yml\" sets no cache-mode, and the low-trust \"issue_comment\" event starts this workflow, so the called workflow can request cache writes"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("set cache-mode: read or cache-mode: none on this job or the workflow")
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
