use crate::common::{
    ProjectFixture, applied_fix, applied_manifest_fixes, applied_workflow_fixes, findings,
    manifest_findings, workflow_findings,
};
use actionlint_diagnostic::FixApplicability;
use indoc::indoc;

const RULE: &str = "workspace-relative-uses";

#[test]
fn a_workspace_path_in_an_action_manifest_is_a_warning_with_a_reviewed_fix_to_its_repository() {
    let manifest = indoc! {r#"
        name: n
        description: d
        runs:
          using: composite
          steps:
            - uses: ./inner
            - uses: $/inner
            - uses: "./quoted"
    "#};
    let findings = manifest_findings(manifest, RULE);
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [
            (
                "workspace-path-in-action-manifest",
                "\"./inner\" reads the workspace of the calling job, which holds what the caller checked out",
                Some("write \"$/inner\" to run the action from the repository of this action at the same revision"),
            ),
            (
                "workspace-path-in-action-manifest",
                "\"./quoted\" reads the workspace of the calling job, which holds what the caller checked out",
                Some("write \"$/quoted\" to run the action from the repository of this action at the same revision"),
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: applied_manifest_fixes(manifest, RULE),
        expected: [
            applied_fix(
                "Write \"$/inner\"",
                FixApplicability::NeedsReview,
                &manifest.replace("- uses: ./inner", "- uses: $/inner"),
                &["workspace-path-in-action-manifest"],
            ),
            applied_fix(
                "Write \"$/quoted\"",
                FixApplicability::NeedsReview,
                &manifest.replace("\"./quoted\"", "\"$/quoted\""),
                &["workspace-path-in-action-manifest"],
            ),
        ]
    );
}

#[test]
fn a_workspace_path_in_a_workflow_is_information_with_a_fix_to_review_when_no_checkout_is_known() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          self-hosted:
            runs-on: self-hosted
            steps:
              - uses: ./local
          checked-out:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v6
              - uses: ./local
          other-repository:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v6
                with:
                  repository: other/repository
              - uses: ./local
          self-repository:
            runs-on: ubuntu-latest
            steps:
              - uses: $/local
    "#};
    let findings = workflow_findings(workflow, RULE);
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [
            (
                "workspace-path-without-a-known-checkout",
                "\"./local\" reads the runner workspace, and no earlier step is known to check out this repository there",
                Some("write \"$/local\" to run the action from this repository at the revision of the run"),
            ),
            (
                "workspace-path-without-a-known-checkout",
                "\"./local\" reads the runner workspace, and no earlier step is known to check out this repository there",
                Some("write \"$/local\" to run the action from this repository at the revision of the run"),
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(workflow, RULE)
            .into_iter()
            .map(|applied| (applied.title, applied.applicability))
            .collect::<Vec<_>>(),
        expected: [
            ("Write \"$/local\"".to_owned(), FixApplicability::NeedsReview),
            ("Write \"$/local\"".to_owned(), FixApplicability::NeedsReview),
        ]
    );
}

#[test]
fn a_workspace_path_before_any_checkout_offers_the_action_repository_to_review() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: ./local
    "#};
    similar_asserts::assert_eq!(
        actual: workflow_findings(workflow, RULE),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(workflow, "missing-local-action"),
        expected: [applied_fix(
            "Write \"$/local\"",
            FixApplicability::NeedsReview,
            &workflow.replace("./local", "$/local"),
            &[],
        )]
    );
}

#[test]
fn a_workspace_path_after_a_checkout_with_default_inputs_is_no_finding_even_after_other_steps() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v6
              - run: npm ci
              - uses: ./first
              - uses: ./second
    "#};
    similar_asserts::assert_eq!(
        actual: workflow_findings(workflow, RULE),
        expected: []
    );
}

#[test]
fn a_workspace_path_that_local_actions_maps_to_a_source_directory_is_no_finding() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: self-hosted
                steps:
                  - uses: ./generated
                  - uses: ./unmapped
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
                - uses: ./generated
        "#},
    );
    fixture.local_action_source("generated", "actions/source");
    similar_asserts::assert_eq!(
        actual: findings(&fixture.build(), RULE)
            .iter()
            .map(|finding| (finding.document.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>(),
        expected: [("workflow.yml", "./unmapped")]
    );
}
