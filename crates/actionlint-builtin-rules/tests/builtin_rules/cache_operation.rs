use crate::common::{Finding, ProjectFixture, findings, manifest_findings, workflow_findings};
use indoc::indoc;

fn found(findings: &[Finding]) -> Vec<(&str, &str, &str, Option<&str>)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.document.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect()
}

#[test]
fn a_cache_save_under_a_read_cache_mode_of_the_job_from_the_go_fixture_is_reported() {
    let findings = workflow_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/cache-operation/step-cannot-operate-with-effective-cache-mode.yml"
        ),
        "cache-operation",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "workflow.yml",
            "actions/cache/save@v4",
            "\"actions/cache/save\" cannot save caches under cache-mode \"read\" of its job, and the step succeeds without it",
            Some(
                "GitHub logs \"cache write denied: token has no writable scopes\". Remove the step, or choose a cache action and a cache-mode that allow the operation"
            ),
        )]
    );
    similar_asserts::assert_eq!(actual: findings[0].code, expected: "cache-operation-blocked-by-cache-mode");
}

#[test]
fn each_cache_action_is_checked_against_the_cache_mode_that_applies_to_its_job() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            cache-mode: write-only
            jobs:
              inherits-write-only:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/cache/restore@v4
                  - uses: actions/cache/save@v4
                  - uses: actions/cache@v4
              none:
                runs-on: ubuntu-latest
                cache-mode: none
                steps:
                  - uses: Actions/Cache@v4
                  - uses: actions/cache/Save@v4
                  - uses: actions/cache/save
                  - uses: actions/cache/save@${{ inputs.version }}
                  - uses: actions/checkout@v4
              read-and-write:
                runs-on: ubuntu-latest
                cache-mode: write
                steps:
                  - uses: actions/cache/restore@v4
                  - uses: actions/cache/save@v4
        "#},
        "cache-operation",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        expected: [
            (
                "actions/cache/restore@v4",
                "\"actions/cache/restore\" cannot restore caches under cache-mode \"write-only\" of its workflow, and the step succeeds without it",
                Some(
                    "GitHub logs \"cache read denied: token has no readable scopes\". Remove the step, or choose a cache action and a cache-mode that allow the operation"
                ),
            ),
            (
                "Actions/Cache@v4",
                "\"Actions/Cache\" cannot restore or save caches under cache-mode \"none\" of its job, and the step succeeds without it",
                Some(
                    "GitHub logs \"cache read denied\" when it restores and \"cache write denied\" when it saves. Remove the step, or choose a cache action and a cache-mode that allow the operation"
                ),
            ),
        ]
    );
}

#[test]
fn a_composite_action_step_has_no_cache_mode_of_its_own() {
    let findings = manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: actions/cache/save@v4
        "#},
        "cache-operation",
    );
    similar_asserts::assert_eq!(actual: findings, expected: []);
}

#[test]
fn a_cache_save_in_a_called_workflow_under_the_caller_cache_mode_from_the_go_fixture_is_reported() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        include_str!(
            "../../../../tests/fixtures/go-codes/cache-operation/call-cannot-operate-with-caller-imposed-cache-mode/.github/workflows/caller.yml"
        ),
    );
    let callee = fixture.workflow(
        "callee.yml",
        include_str!(
            "../../../../tests/fixtures/go-codes/cache-operation/call-cannot-operate-with-caller-imposed-cache-mode/.github/workflows/callee.yml"
        ),
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/callee.yml", callee);
    let findings = findings(&fixture.build(), "cache-operation");
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "callee.yml",
            "actions/cache/save@v4",
            "\"actions/cache/save\" cannot save caches under cache-mode \"read\" of the calling job, and the step succeeds without it",
            Some(
                "GitHub logs \"cache write denied: token has no writable scopes\". Remove the step, or choose a cache action and a cache-mode that allow the operation"
            ),
        )]
    );
}

#[test]
fn a_called_job_with_its_own_cache_mode_ignores_the_caller_cache_mode() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        indoc! {r#"
            on: push
            jobs:
              call:
                cache-mode: read
                uses: ./callee.yml
              unrestricted:
                uses: ./callee.yml
        "#},
    );
    let callee = fixture.workflow(
        "callee.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              own-mode:
                runs-on: ubuntu-latest
                cache-mode: read
                steps:
                  - uses: actions/cache/restore@v4
              inherited:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/cache/restore@v4
                  - uses: actions/cache/save@v4
        "#},
    );
    fixture.resolve_jobs_to_workflow("./callee.yml", callee);
    let findings = findings(&fixture.build(), "cache-operation");
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.text.as_str())
            .collect::<Vec<_>>(),
        expected: ["actions/cache/save@v4"]
    );
}

#[test]
fn a_called_job_asking_for_more_cache_access_than_the_caller_from_the_go_fixture_is_reported() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        include_str!(
            "../../../../tests/fixtures/go-codes/workflow-call/nested-job-requests-more-cache-access/.github/workflows/caller.yml"
        ),
    );
    let callee = fixture.workflow(
        "callee.yml",
        include_str!(
            "../../../../tests/fixtures/go-codes/workflow-call/nested-job-requests-more-cache-access/.github/workflows/callee.yml"
        ),
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/callee.yml", callee);
    let findings: Vec<Finding> = findings(&fixture.build(), "workflow-call")
        .into_iter()
        .filter(|finding| finding.code == "called-workflow-requests-more-cache-access")
        .collect();
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "caller.yml",
            "./.github/workflows/callee.yml",
            "reusable workflow \"./.github/workflows/callee.yml\" sets cache-mode \"write\" on its job \"test\", more cache access than cache-mode \"read\" of this job",
            Some("lower the cache-mode of job \"test\", or raise the cache-mode of this job"),
        )]
    );
}

#[test]
fn the_cache_mode_ceiling_reaches_through_a_called_job_without_its_own_cache_mode() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        indoc! {r#"
            on: push
            cache-mode: read
            jobs:
              call:
                uses: ./middle.yml
        "#},
    );
    let middle = fixture.workflow(
        "middle.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              nested:
                uses: ./inner.yml
        "#},
    );
    let inner = fixture.workflow(
        "inner.yml",
        indoc! {r#"
            on: workflow_call
            cache-mode: none
            jobs:
              workflow-mode:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              write-only:
                runs-on: ubuntu-latest
                cache-mode: write-only
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./middle.yml", middle);
    fixture.resolve_jobs_to_workflow("./inner.yml", inner);
    let findings: Vec<Finding> = findings(&fixture.build(), "workflow-call")
        .into_iter()
        .filter(|finding| finding.code == "called-workflow-requests-more-cache-access")
        .collect();
    similar_asserts::assert_eq!(
        actual: found(&findings)
            .iter()
            .map(|(document, text, message, _)| (*document, *text, *message))
            .collect::<Vec<_>>(),
        expected: [(
            "middle.yml",
            "./inner.yml",
            "reusable workflow \"./inner.yml\" sets cache-mode \"write-only\" on its job \"write-only\", more cache access than cache-mode \"read\" of this job",
        )]
    );
}
