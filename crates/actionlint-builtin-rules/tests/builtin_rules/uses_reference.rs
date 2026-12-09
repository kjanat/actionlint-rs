use crate::common::{ProjectFixture, findings, texts};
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
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        wordings,
        [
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
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "invalid-uses-reference", "builtin:checkout")]
    );
    assert_eq!(findings[0].message, "repository reference has no @ref");
}
