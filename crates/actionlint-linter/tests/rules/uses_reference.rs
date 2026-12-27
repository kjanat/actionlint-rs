use crate::common::ProjectFixture;
use crate::common::applied_fix;
use crate::common::applied_workflow_fixes;
use crate::common::findings;
use crate::common::texts;
use actionlint_diagnostics::FixApplicability;
use indoc::formatdoc;
use indoc::indoc;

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
                "repository \"org with space/repo with space\" contains a space, so GitHub can't find it",
                None
            ),
            (
                "repository \"owner/repoU+0009name\" contains a tab, so GitHub can't find it",
                None
            ),
            (
                "repository \"actions/../checkout\" has a \".\" or \"..\" part, so GitHub can't find it",
                None
            ),
            (
                "ref \"v4 x\" contains a space, so GitHub can't find that version",
                None
            ),
            (
                "repository \"own:er/repo\" contains \":\", so GitHub can't find it",
                None
            ),
            (
                "repository \"builtin:actions/checkout\" contains \":\", so GitHub can't find it",
                None
            ),
            (
                "repository \"org with space/repo/.github/workflows/called.yml\" contains a space, so GitHub can't find it",
                None
            ),
            (
                "repository \"org with space/repo\" contains a space, so GitHub can't find it",
                None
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
    similar_asserts::assert_eq!(actual: findings[0].message, expected: "\"builtin:checkout\" has no version, write it as owner/repo@ref");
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
                "image \"alpine:\" ends in \":\" without a tag, so the job can't pull it",
                None,
            ),
            (
                "character-not-allowed-in-docker-image",
                "docker://alpine%zz",
                "image \"alpine%zz\" contains \"%\", so the job can't pull it",
                None,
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
            "image \"alpine:\" ends in \":\" without a tag, so the job can't pull it".to_owned(),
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
                "\".github/workflows/ci.yaml\" is a workflow, a step can only use an action",
                Some("a workflow goes in jobs.<job_id>.uses"),
            ),
            (
                "action.yml",
                "step-uses-names-a-workflow-file",
                "octo-org/repo/.github/workflows/ci.yml@v1",
                "\".github/workflows/ci.yml\" is a workflow, a step can only use an action",
                Some("a workflow goes in jobs.<job_id>.uses"),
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
