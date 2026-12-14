use crate::common::{ProjectFixture, applied_fix, applied_workflow_fixes, findings, texts};
use actionlint_diagnostic::FixApplicability;
use indoc::{formatdoc, indoc};

const RULE: &str = "uses-reference";

#[test]
fn repository_references_github_cannot_resolve_are_reported_at_the_uses_value() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: org with space/repo with space@v2
                  - uses: "owner/repo\tname@v2"
                  - uses: owner/repo@v2
                  - uses: actions/../checkout@v4
                  - uses: actions/checkout@v4 x
                  - uses: own:er/repo@v1
                  - uses: builtin:actions/checkout@v4
              call:
                uses: org with space/repo/.github/workflows/called.yml@v1
              unmeasured:
                uses: owner/../repo/.github/workflows/called.yml@v1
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
                - uses: org with space/repo@v2
        "#},
    );
    let findings = findings(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "unresolvable-repository-reference",
                "org with space/repo with space@v2"
            ),
            (
                "workflow.yml",
                "unresolvable-repository-reference",
                "\"owner/repo\\tname@v2\""
            ),
            (
                "workflow.yml",
                "unresolvable-repository-reference",
                "actions/../checkout@v4"
            ),
            (
                "workflow.yml",
                "unresolvable-repository-reference",
                "actions/checkout@v4 x"
            ),
            (
                "workflow.yml",
                "unresolvable-repository-reference",
                "own:er/repo@v1"
            ),
            (
                "workflow.yml",
                "unresolvable-repository-reference",
                "builtin:actions/checkout@v4"
            ),
            (
                "workflow.yml",
                "unresolvable-reusable-workflow-reference",
                "org with space/repo/.github/workflows/called.yml@v1"
            ),
            (
                "action.yml",
                "unresolvable-repository-reference",
                "org with space/repo@v2"
            ),
        ]
    );
    let wordings: Vec<(&str, Option<&str>)> = findings
        .iter()
        .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
        .collect();
    similar_asserts::assert_eq!(
        actual: wordings,
        expected: [
            (
                "repository path \"org with space/repo with space\" holds U+0020, and GitHub resolves no repository with it",
                Some("write the owner and repository name without U+0020")
            ),
            (
                "repository path \"owner/repoU+0009name\" holds U+0009, and GitHub resolves no repository with it",
                Some("write the owner and repository name without U+0009")
            ),
            (
                "repository path \"actions/../checkout\" holds a \".\" or \"..\" segment, and GitHub resolves no repository with it",
                Some("write the owner and repository name without \".\" and \"..\" segments")
            ),
            (
                "ref \"v4 x\" holds U+0020, and GitHub finds no version with it",
                Some("write the ref without U+0020")
            ),
            (
                "repository path \"own:er/repo\" holds \":\", and GitHub resolves no repository with it",
                Some("write the owner and repository name without \":\"")
            ),
            (
                "repository path \"builtin:actions/checkout\" holds \":\", and GitHub resolves no repository with it",
                Some("write the owner and repository name without \":\"")
            ),
            (
                "repository path \"org with space/repo/.github/workflows/called.yml\" holds U+0020, and GitHub resolves no repository with it",
                Some("write the owner and repository name without U+0020")
            ),
            (
                "repository path \"org with space/repo\" holds U+0020, and GitHub resolves no repository with it",
                Some("write the owner and repository name without U+0020")
            ),
        ]
    );
}

#[test]
fn a_builtin_name_without_a_ref_is_an_invalid_uses_reference() {
    let findings = crate::common::workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: builtin:checkout
        "#},
        "syntax-check",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "invalid-uses-reference", "builtin:checkout")]
    );
    similar_asserts::assert_eq!(actual: findings[0].message, expected: "repository reference has no @ref");
}

#[test]
fn a_docker_image_with_an_empty_tag_or_a_character_outside_image_names_is_reported() {
    let findings = crate::common::workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: 'docker://alpine:'
                  - uses: docker://alpine%zz
                  - uses: docker://ghcr.io/owner/image:1.2@sha256:abcd
              call:
                uses: 'docker://alpine:'
        "#},
        RULE,
    );
    let wordings: Vec<(&str, &str, &str, Option<&str>)> = findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: wordings,
        expected: [
            (
                "empty-docker-image-tag",
                "'docker://alpine:'",
                "image \"alpine:\" ends in \":\" without a tag, and the job fails while it pulls the image, before its first step",
                Some("write the tag after \":\", or remove \":\""),
            ),
            (
                "character-not-allowed-in-docker-image",
                "docker://alpine%zz",
                "image \"alpine%zz\" holds \"%\", and the job fails while it pulls the image, before its first step",
                Some("write the image name without \"%\""),
            ),
        ]
    );
    let composite: Vec<(String, String)> = crate::common::manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: 'docker://alpine:'
        "#},
        RULE,
    )
    .into_iter()
    .map(|finding| (finding.code, finding.message))
    .collect();
    similar_asserts::assert_eq!(
        actual: composite,
        expected: [(
            "empty-docker-image-tag".to_owned(),
            "image \"alpine:\" ends in \":\" without a tag, and the job fails while it pulls the image".to_owned(),
        )]
    );
}

#[test]
fn a_step_that_names_a_workflow_file_finds_no_action() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo-org/repo/.github/workflows/ci.yaml@v1
                  - uses: octo-org/repo/actions/setup@v1
              call:
                uses: octo-org/repo/.github/workflows/ci.yml@v1
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: Example
            description: Example action
            runs:
              using: composite
              steps:
                - uses: octo-org/repo/.github/workflows/ci.yml@v1
        "#},
    );
    let found = findings(&fixture.build(), RULE);
    let wordings: Vec<(&str, &str, &str, &str, Option<&str>)> = found
        .iter()
        .map(|finding| {
            (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: wordings,
        expected: [
            (
                "workflow.yml",
                "step-uses-names-a-workflow-file",
                "octo-org/repo/.github/workflows/ci.yaml@v1",
                "step uses path \".github/workflows/ci.yaml\", which names a workflow file, and GitHub rejects the workflow file",
                Some("call the reusable workflow from jobs.<job_id>.uses"),
            ),
            (
                "action.yml",
                "composite-step-uses-names-a-workflow-file",
                "octo-org/repo/.github/workflows/ci.yml@v1",
                "step uses path \".github/workflows/ci.yml\", which names a workflow file, and the runner fails the step",
                Some("call the reusable workflow from jobs.<job_id>.uses"),
            ),
        ]
    );
}

#[test]
fn a_docker_image_with_an_empty_tag_loses_its_colon() {
    let workflow = |image: &str| {
        formatdoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: {image}
        "#}
    };
    for (written, fixed) in [
        ("'docker://alpine:'", "'docker://alpine'"),
        ("\"docker://alpine:\"", "\"docker://alpine\""),
    ] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&workflow(written), RULE),
            expected: [applied_fix(
                "Delete \":\"",
                FixApplicability::NeedsReview,
                &workflow(fixed),
                &[],
            )],
            "{written}"
        );
    }
}
