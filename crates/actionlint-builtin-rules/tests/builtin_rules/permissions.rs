use crate::common::{
    ProjectFixture, applied_fix, applied_workflow_fixes, findings, texts, workflow_findings,
};
use actionlint_diagnostic::FixApplicability;
use indoc::{formatdoc, indoc};

#[test]
fn permissions_reports_workflow_and_job_blocks() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            permissions:
              contents: execute
              issue: read
            jobs:
              test:
                runs-on: ubuntu-latest
                permissions: read-everything
                steps:
                  - run: echo
              other:
                runs-on: ubuntu-latest
                permissions:
                  id-token: read
                steps:
                  - run: echo
        "#},
        "permissions",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| {
                (
                    finding.code.as_str(),
                    finding.text.as_str(),
                    finding.message.as_str(),
                    finding.help.as_deref(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [
            (
                "invalid-permission-level",
                "execute",
                "\"execute\" is not an access level of contents",
                Some("it accepts \"read\", \"write\", \"none\"")
            ),
            (
                "unknown-permission-scope",
                "issue",
                "\"issue\" is not a permission scope",
                Some(
                    "the scopes are \"actions\", \"artifact-metadata\", \"attestations\", \"checks\", \"code-quality\", \"contents\", \"copilot-requests\", \"deployments\", \"discussions\", \"drives\", \"id-token\", \"issues\", \"models\", \"packages\", \"pages\", \"pull-requests\", \"repository-projects\", \"security-events\", \"statuses\", \"vulnerability-alerts\""
                )
            ),
            (
                "invalid-permission-level",
                "read",
                "\"read\" is not an access level of id-token",
                Some("it accepts \"write\", \"none\"")
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(
            indoc! {r#"
                on: push
                permissions: read-everything
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            "syntax-check"
        )),
        expected: [("workflow.yml", "disallowed-value", "read-everything")]
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on: push
                permissions:
                  contents: execute
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            "syntax-check"
        ),
        expected: []
    );
}

fn call_findings(caller_permissions: &str, called: &str) -> Vec<crate::common::Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        &formatdoc!(
            r#"
                on: push
                {caller_permissions}jobs:
                  call:
                    uses: ./.github/workflows/called.yml
            "#
        ),
    );
    let called = fixture.workflow(".github/workflows/called.yml", called);
    fixture.resolve_jobs_to_workflow("./.github/workflows/called.yml", called);
    findings(&fixture.build(), "workflow-call")
}

#[test]
fn a_called_workflow_cannot_request_more_than_the_caller_grants() {
    let called = indoc! {r#"
        on: workflow_call
        permissions:
          contents: write
        jobs:
          publish:
            runs-on: ubuntu-latest
            permissions:
              packages: write
              contents: read
            steps:
              - run: echo
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    let findings = call_findings(
        indoc! {r#"
        permissions:
          contents: read
    "#},
        called,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "caller.yml",
                "called-workflow-requests-more-permissions",
                "./.github/workflows/called.yml"
            ),
            (
                "caller.yml",
                "called-workflow-requests-more-permissions",
                "./.github/workflows/called.yml"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[1].message,
        expected: "reusable workflow \"./.github/workflows/called.yml\" fails to start: the workflow requests contents: write (allowed read), more than this job grants"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "reusable workflow \"./.github/workflows/called.yml\" fails to start: its job \"publish\" requests packages: write (allowed none), more than this job grants"
    );
    similar_asserts::assert_eq!(actual: call_findings("permissions: write-all\n", called), expected: []);
    similar_asserts::assert_eq!(actual: call_findings("", called), expected: []);
}

#[test]
fn write_all_grants_models_only_read() {
    let called = indoc! {r#"
        on: workflow_call
        jobs:
          infer:
            runs-on: ubuntu-latest
            permissions:
              models: read
            steps:
              - run: echo
    "#};
    similar_asserts::assert_eq!(actual: call_findings("permissions: write-all\n", called), expected: []);
    similar_asserts::assert_eq!(
        actual: call_findings("permissions: {}\n", called)[0].message,
        expected: "reusable workflow \"./.github/workflows/called.yml\" fails to start: its job \"infer\" requests models: read (allowed none), more than this job grants"
    );
}

fn workflow_with_permissions(permissions: &str) -> String {
    formatdoc! {r#"
        on: push
        permissions:
        {permissions}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#}
}

#[test]
fn a_misspelled_scope_or_level_is_renamed_to_its_one_close_spelling() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            &workflow_with_permissions("  issue: read\n  contents: Write"),
            "permissions"
        ),
        expected: [
            applied_fix(
                r#"Rename "issue" to "issues""#,
                FixApplicability::NeedsReview,
                &workflow_with_permissions("  issues: read\n  contents: Write"),
                &["invalid-permission-level"]
            ),
            applied_fix(
                r#"Rename "Write" to "write""#,
                FixApplicability::Safe,
                &workflow_with_permissions("  issue: read\n  contents: write"),
                &["unknown-permission-scope"]
            ),
        ]
    );
}

#[test]
fn two_unknown_scopes_close_to_one_scope_get_renames_that_need_review() {
    let permissions = "  pull_requests: read\n  pull-request: read";
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow_with_permissions(permissions), "permissions"),
        expected: [
            applied_fix(
                r#"Rename "pull_requests" to "pull-requests""#,
                FixApplicability::NeedsReview,
                &workflow_with_permissions("  pull-requests: read\n  pull-request: read"),
                &["unknown-permission-scope"]
            ),
            applied_fix(
                r#"Rename "pull-request" to "pull-requests""#,
                FixApplicability::NeedsReview,
                &workflow_with_permissions("  pull_requests: read\n  pull-requests: read"),
                &["unknown-permission-scope"]
            ),
        ]
    );
}

#[test]
fn a_scope_close_only_to_a_scope_the_block_already_grants_gets_no_rename() {
    let text = workflow_with_permissions("  issue: read\n  issues: write");
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(&text, "permissions")),
        expected: [("workflow.yml", "unknown-permission-scope", "issue")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&text, "permissions"), expected: []);
}
