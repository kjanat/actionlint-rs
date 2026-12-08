use crate::common::{ProjectFixture, findings, texts, workflow_findings};

#[test]
fn permissions_reports_workflow_and_job_blocks() {
    let findings = workflow_findings(
        "on: push\npermissions:\n  contents: execute\n  issue: read\njobs:\n  test:\n    runs-on: ubuntu-latest\n    permissions: read-everything\n    steps:\n      - run: echo\n  other:\n    runs-on: ubuntu-latest\n    permissions:\n      id-token: read\n    steps:\n      - run: echo\n",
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
        "\"execute\" is not an access level of contents; it accepts \"read\", \"write\", \"none\""
    );
    assert_eq!(
        findings[2].message,
        "\"read\" is not an access level of id-token; it accepts \"write\", \"none\""
    );
    assert!(
        findings[1]
            .message
            .starts_with("\"issue\" is not a permission scope; the scopes are \"actions\", ")
    );
    assert_eq!(
        texts(&workflow_findings(
            "on: push\npermissions: read-everything\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
            "syntax-check"
        )),
        [("workflow.yml", "disallowed-value", "read-everything")]
    );
    assert_eq!(
        workflow_findings(
            "on: push\npermissions:\n  contents: execute\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
            "syntax-check"
        ),
        []
    );
}

fn call_findings(caller_permissions: &str, called: &str) -> Vec<crate::common::Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        &format!(
            "on: push\n{caller_permissions}jobs:\n  call:\n    uses: ./.github/workflows/called.yml\n"
        ),
    );
    let called = fixture.workflow(".github/workflows/called.yml", called);
    fixture.resolve_jobs_to_workflow("./.github/workflows/called.yml", called);
    findings(&fixture.build(), "workflow-call")
}

#[test]
fn a_called_workflow_cannot_request_more_than_the_caller_grants() {
    let called = "on: workflow_call\npermissions:\n  contents: write\njobs:\n  publish:\n    runs-on: ubuntu-latest\n    permissions:\n      packages: write\n      contents: read\n    steps:\n      - run: echo\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n";
    let findings = call_findings("permissions:\n  contents: read\n", called);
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
    let called = "on: workflow_call\njobs:\n  infer:\n    runs-on: ubuntu-latest\n    permissions:\n      models: read\n    steps:\n      - run: echo\n";
    assert_eq!(call_findings("permissions: write-all\n", called), []);
    assert_eq!(
        call_findings("permissions: {}\n", called)[0].message,
        "reusable workflow \"./.github/workflows/called.yml\" fails to start: its job \"infer\" requests models: read (allowed none), more than this job grants"
    );
}
