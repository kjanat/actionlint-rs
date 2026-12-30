use actionlint_linter::analysis::analyze;
use actionlint_linter::rules::builtin_rule_set;

use crate::common::ProjectFixture;
use crate::common::findings;
use crate::common::manifest_findings;
use crate::common::texts;
use crate::common::workflow_findings;
use indoc::formatdoc;
use indoc::indoc;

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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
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
    similar_asserts::assert_eq!(actual: findings[1].message, expected: findings[0].message);
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "action \"actions/setup-node@v4\" uses \"v4\", and that can point to different code tomorrow"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("use the full commit SHA")
    );
}

#[test]
fn require_commit_hash_project_from_the_go_implementation() {
    let findings = workflow_findings(
        include_str!("testdata/unpinned_reference/require_commit_hash_test.yaml"),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: findings[3].message,
        expected: "reusable workflow \"some-owner/some-repo/.github/workflows/ci.yaml@v1\" uses \"v1\", and that can point to different code tomorrow"
    );
    similar_asserts::assert_eq!(
        actual: findings[3].help.as_deref(),
        expected: Some("use the full commit SHA")
    );
}

#[test]
fn require_commit_hash_docker_project_from_the_go_implementation() {
    let findings = workflow_findings(
        include_str!("testdata/unpinned_reference/require_commit_hash_docker.yaml"),
        RULE,
    );
    let code = "container-image-not-pinned-to-digest";
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "container image \"docker://alpine:3.20\" has no digest, so it can change later"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("pin it with @ and the digest")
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
    similar_asserts::assert_eq!(actual: reported_codes_for_step_uses("o/r@v"), expected: action);
    similar_asserts::assert_eq!(actual: reported_codes_for_step_uses("o/r/p@v"), expected: action);
    similar_asserts::assert_eq!(actual: reported_codes_for_step_uses("o//r@v"), expected: action);
    similar_asserts::assert_eq!(actual: reported_codes_for_step_uses("self:o/r@v"), expected: action);
    similar_asserts::assert_eq!(
        actual: reported_codes_for_step_uses("docker://x@sha256:ab"),
        expected: container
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
        similar_asserts::assert_eq!(
            actual: reported_codes_for_step_uses(unreported),
            expected: [] as [String; 0],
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
        similar_asserts::assert_eq!(
            actual: reported_codes_for_step_uses(pinned),
            expected: [] as [String; 0],
            "{pinned}"
        );
    }
    let container = ["container-image-not-pinned-to-digest".to_owned()];
    for unpinned in [
        "o/r@11bd71901bbe5b1630ceea73d27597364c9af68",
        "o/r@11bd71901bbe5b1630ceea73d27597364c9af68g",
    ] {
        similar_asserts::assert_eq!(
            actual: reported_codes_for_step_uses(unpinned),
            expected: ["action-not-pinned-to-commit".to_owned()],
            "{unpinned}"
        );
    }
    for unpinned in [
        "docker://alpine@sha256",
        "docker://alpine@SHA256:f3302f1e3ff5f4d94d6a7d3f2e148b2c",
        "docker://alpine@sha256::f3302f1e3ff5f4d94d6a7d3f2e148b2c",
        "docker://alpine@sha256:f3302f1e3ff5f4d94d6a7d3f2e148b2g",
    ] {
        similar_asserts::assert_eq!(
            actual: reported_codes_for_step_uses(unpinned),
            expected: container,
            "{unpinned}"
        );
    }
}

#[derive(Debug, PartialEq)]
struct ReportedPin {
    message: String,
    help: Option<String>,
    replaced_texts: Vec<(String, String)>,
}

#[test]
fn a_ref_the_resolver_resolved_offers_its_commit_as_a_pin() {
    let step_commit = "08c6903cd8c0fde910a37f88322edcfb5dd907a8";
    let workflow_commit = "1f1b2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8";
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
                  - uses: "actions/cache@v4"
              call:
                uses: o/r/.github/workflows/w.yml@main
        "#},
    );
    fixture.remote_manifest(
        "actions",
        "setup-node",
        "v4",
        "actions/setup-node@v4",
        "name: Setup Node\n",
    );
    fixture.remote_manifest(
        "actions",
        "cache",
        "v4",
        "actions/cache@v4",
        "name: Cache\n",
    );
    fixture.remote_workflow(
        "o",
        "r",
        "main",
        "o/r/.github/workflows/w.yml@main",
        "on: workflow_call\n",
    );
    fixture.record_resolved_commit("actions/setup-node@v4", step_commit);
    fixture.record_resolved_commit("actions/cache@v4", step_commit);
    fixture.record_resolved_commit("o/r/.github/workflows/w.yml@main", workflow_commit);
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    let pins: Vec<ReportedPin> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == RULE)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            let replaced_texts = diagnostic
                .fixes()
                .iter()
                .flat_map(|fix| fix.edits())
                .map(|edit| {
                    (
                        source.slice(edit.location.span).unwrap().to_owned(),
                        edit.replacement.clone(),
                    )
                })
                .collect();
            ReportedPin {
                message: diagnostic.message().to_owned(),
                help: diagnostic.help().map(str::to_owned),
                replaced_texts,
            }
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: pins,
        expected: [
            ReportedPin {
                message: "action \"actions/setup-node@v4\" uses \"v4\", and that can point to different code tomorrow".to_owned(),
                help: None,
                replaced_texts: vec![("v4".to_owned(), step_commit.to_owned())],
            },
            ReportedPin {
                message: "action \"actions/cache@v4\" uses \"v4\", and that can point to different code tomorrow".to_owned(),
                help: None,
                replaced_texts: vec![("v4".to_owned(), step_commit.to_owned())],
            },
            ReportedPin {
                message: "reusable workflow \"o/r/.github/workflows/w.yml@main\" uses \"main\", and that can point to different code tomorrow"
                    .to_owned(),
                help: None,
                replaced_texts: vec![("main".to_owned(), workflow_commit.to_owned())],
            },
        ]
    );
}

#[test]
fn a_ref_written_with_an_escape_names_its_commit_without_a_fix() {
    let commit = "08c6903cd8c0fde910a37f88322edcfb5dd907a8";
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: "o/r@v\x34"
        "#},
    );
    fixture.remote_manifest("o", "r", "v4", "o/r@v4", "name: R\n");
    fixture.record_resolved_commit("o/r@v4", commit);
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    let pins: Vec<(Option<&str>, usize)> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == RULE)
        .map(|diagnostic| (diagnostic.help(), diagnostic.fixes().len()))
        .collect();
    similar_asserts::assert_eq!(
        actual: pins,
        expected: [(
            Some(
                "\"v4\" is commit 08c6903cd8c0fde910a37f88322edcfb5dd907a8 now"
            ),
            0
        )]
    );
}
