use crate::common::{ProjectFixture, findings, manifest_findings, texts, workflow_findings};
use indoc::{formatdoc, indoc};

const RULE: &str = "unpinned-reference";

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/setup-node@v4
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: actions/setup-node@v4
        "#},
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "action-not-pinned-to-commit",
                "actions/setup-node@v4"
            ),
            (
                "action.yml",
                "action-not-pinned-to-commit",
                "actions/setup-node@v4"
            ),
        ]
    );
    assert_eq!(findings[0].message, findings[1].message);
    assert_eq!(
        findings[0].message,
        "action \"actions/setup-node@v4\" uses ref \"v4\""
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("pin it to a full commit SHA of 40 or 64 hexadecimal digits")
    );
}

#[test]
fn require_commit_hash_project_from_the_go_implementation() {
    let findings = workflow_findings(
        include_str!("testdata/unpinned_reference/require_commit_hash_test.yaml"),
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "action-not-pinned-to-commit",
                "some-owner/some-action@main"
            ),
            (
                "workflow.yml",
                "action-not-pinned-to-commit",
                "some-owner/some-action@v1.2.3"
            ),
            (
                "workflow.yml",
                "action-not-pinned-to-commit",
                "some-owner/some-action@11bd719"
            ),
            (
                "workflow.yml",
                "reusable-workflow-not-pinned-to-commit",
                "some-owner/some-repo/.github/workflows/ci.yaml@v1"
            ),
        ]
    );
    assert_eq!(
        findings[3].message,
        "reusable workflow \"some-owner/some-repo/.github/workflows/ci.yaml@v1\" uses ref \"v1\""
    );
    assert_eq!(
        findings[3].help.as_deref(),
        Some("pin it to a full commit SHA of 40 or 64 hexadecimal digits")
    );
}

#[test]
fn require_commit_hash_docker_project_from_the_go_implementation() {
    let findings = workflow_findings(
        include_str!("testdata/unpinned_reference/require_commit_hash_docker.yaml"),
        RULE,
    );
    let code = "container-image-not-pinned-to-digest";
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", code, "docker://alpine:3.20"),
            ("workflow.yml", code, "docker://alpine"),
            ("workflow.yml", code, "docker://alpine@sha256:beef"),
            ("workflow.yml", code, "docker://registry:5000/image:1.0"),
            (
                "workflow.yml",
                code,
                "docker://image:sha256:f3302f1e3ff5f4d94d6a7d3f2e148b2cca81073dc03822b6b16300b6319dd178"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "container image \"docker://alpine:3.20\" has no digest"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("pin it as docker://IMAGE@ALGORITHM:HEX")
    );
}

fn reported_codes_for_step_uses(uses: &str) -> Vec<String> {
    manifest_findings(
        &formatdoc!(
            r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - uses: "{uses}"
            "#
        ),
        RULE,
    )
    .into_iter()
    .map(|finding| finding.code)
    .collect()
}

#[test]
fn reference_forms_from_the_go_unit_test_table() {
    let action = ["action-not-pinned-to-commit".to_owned()];
    let container = ["container-image-not-pinned-to-digest".to_owned()];
    assert_eq!(reported_codes_for_step_uses("o/r@v"), action);
    assert_eq!(reported_codes_for_step_uses("o/r/p@v"), action);
    assert_eq!(reported_codes_for_step_uses("o//r@v"), action);
    assert_eq!(reported_codes_for_step_uses("self:o/r@v"), action);
    assert_eq!(
        reported_codes_for_step_uses("docker://x@sha256:ab"),
        container
    );
    for unreported in [
        "./a@v",
        "$/a@v",
        "o/r",
        "o/r@",
        "o/@v",
        "https://h/o/r@v",
        "builtin:o/r@v",
        "o/r@v ${{ x }}",
        "docker://alpine:",
        "docker://",
        "o with space/r@v",
        "o/r@v ",
        "./local",
        "$/local",
    ] {
        assert_eq!(
            reported_codes_for_step_uses(unreported),
            [] as [String; 0],
            "{unreported}"
        );
    }
}

#[test]
fn full_commit_ids_and_digests_pass() {
    for pinned in [
        "o/r@11bd71901bbe5b1630ceea73d27597364c9af683",
        "o/r@11BD71901BBE5B1630CEEA73D27597364C9AF683",
        "o/r@9e0151e5c03d787435d0cfd5f087d1899d257458a9e4b1d2880e499d208d7d35",
        "docker://alpine@sha256:f3302f1e3ff5f4d94d6a7d3f2e148b2cca81073dc03822b6b16300b6319dd178",
        "docker://a@sha256+b.c_d-e:f3302f1e3ff5f4d94d6a7d3f2e148b2c",
    ] {
        assert_eq!(
            reported_codes_for_step_uses(pinned),
            [] as [String; 0],
            "{pinned}"
        );
    }
    let container = ["container-image-not-pinned-to-digest".to_owned()];
    for unpinned in [
        "o/r@11bd71901bbe5b1630ceea73d27597364c9af68",
        "o/r@11bd71901bbe5b1630ceea73d27597364c9af68g",
    ] {
        assert_eq!(
            reported_codes_for_step_uses(unpinned),
            ["action-not-pinned-to-commit".to_owned()],
            "{unpinned}"
        );
    }
    for unpinned in [
        "docker://alpine@sha256",
        "docker://alpine@SHA256:f3302f1e3ff5f4d94d6a7d3f2e148b2c",
        "docker://alpine@sha256::f3302f1e3ff5f4d94d6a7d3f2e148b2c",
        "docker://alpine@sha256:f3302f1e3ff5f4d94d6a7d3f2e148b2g",
    ] {
        assert_eq!(
            reported_codes_for_step_uses(unpinned),
            container,
            "{unpinned}"
        );
    }
}
