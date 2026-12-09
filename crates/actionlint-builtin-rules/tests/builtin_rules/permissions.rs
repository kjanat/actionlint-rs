use crate::common::{ProjectFixture, findings, texts, workflow_findings};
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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "invalid-permission-level", "execute"),
            ("workflow.yml", "unknown-permission-scope", "issue"),
            ("workflow.yml", "invalid-permission-level", "read"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "\"execute\" is not an access level of contents"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("it accepts \"read\", \"write\", \"none\"")
    );
    assert_eq!(
        findings[2].message,
        "\"read\" is not an access level of id-token"
    );
    assert_eq!(
        findings[2].help.as_deref(),
        Some("it accepts \"write\", \"none\"")
    );
    assert_eq!(findings[1].message, "\"issue\" is not a permission scope");
    let help = findings[1].help.as_deref().unwrap_or_default();
    assert!(help.starts_with("the scopes are \"actions\", "), "{help}");
    assert_eq!(
        texts(&workflow_findings(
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
        [("workflow.yml", "disallowed-value", "read-everything")]
    );
    assert_eq!(
        workflow_findings(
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
        []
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
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        findings[1].message,
        "reusable workflow \"./.github/workflows/called.yml\" fails to start: the workflow requests contents: write (allowed read), more than this job grants"
    );
    assert_eq!(
        findings[0].message,
        "reusable workflow \"./.github/workflows/called.yml\" fails to start: its job \"publish\" requests packages: write (allowed none), more than this job grants"
    );
    assert_eq!(call_findings("permissions: write-all\n", called), []);
    assert_eq!(call_findings("", called), []);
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
    assert_eq!(call_findings("permissions: write-all\n", called), []);
    assert_eq!(
        call_findings("permissions: {}\n", called)[0].message,
        "reusable workflow \"./.github/workflows/called.yml\" fails to start: its job \"infer\" requests models: read (allowed none), more than this job grants"
    );
}
