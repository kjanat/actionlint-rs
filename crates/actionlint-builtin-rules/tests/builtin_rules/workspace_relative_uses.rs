use crate::common::{
    Finding, ProjectFixture, applied_fix, applied_fixes, applied_manifest_fixes,
    applied_workflow_fixes, findings, manifest_findings, workflow_findings,
};
use actionlint_diagnostic::FixApplicability;
use indoc::{formatdoc, indoc};

const RULE: &str = "workspace-relative-uses";

#[test]
fn a_workspace_path_in_an_action_manifest_is_a_warning_with_a_reviewed_fix_to_its_repository() {
    let manifest = include_str!("fixtures/workspace-paths-in-a-composite-action.yml");
    let findings = manifest_findings(manifest, RULE);
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [
            (
                "workspace-path-without-a-known-checkout",
                "\"./inner\" reads the workspace of the calling job, which holds what the caller checked out",
                Some("write \"$/inner\" to run the action from the repository of this action at the same revision"),
            ),
            (
                "workspace-path-without-a-known-checkout",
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
                &["workspace-path-without-a-known-checkout"],
            ),
            applied_fix(
                "Write \"$/quoted\"",
                FixApplicability::NeedsReview,
                &manifest.replace("\"./quoted\"", "\"$/quoted\""),
                &["workspace-path-without-a-known-checkout"],
            ),
        ]
    );
}

#[test]
fn a_workspace_path_in_a_workflow_is_information_with_a_fix_to_review_when_no_checkout_is_known() {
    let workflow = include_str!("fixtures/workspace-paths-by-checkout-workflow.yml");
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
    let workflow = include_str!("fixtures/workspace-path-before-any-checkout-workflow.yml");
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
    let workflow = include_str!("fixtures/workspace-paths-after-a-checkout-workflow.yml");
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
        include_str!("fixtures/workspace-paths-with-a-mapped-source-directory-workflow.yml"),
    );
    fixture.manifest(
        "action.yml",
        include_str!("fixtures/workspace-path-with-a-mapped-source-directory-action.yml"),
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

#[test]
fn a_skipped_checkout_is_no_known_checkout() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            include_str!("fixtures/workspace-path-after-a-skipped-checkout-workflow.yml"),
            RULE
        )
        .iter()
        .map(|finding| finding.code.as_str())
        .collect::<Vec<_>>(),
        expected: ["workspace-path-without-a-known-checkout"]
    );
}

#[test]
fn a_checkout_of_another_repository_at_the_root_after_this_repository_is_no_known_checkout() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v6
                      - uses: actions/checkout@v6
                        with:
                          repository: other/repository
                      - uses: ./local
            "#},
            RULE
        )
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect::<Vec<_>>(),
        expected: [("workspace-path-without-a-known-checkout", "./local")]
    );
}

#[test]
fn a_checkout_of_another_repository_into_another_directory_keeps_the_root_checkout_known() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v6
                      - uses: actions/checkout@v6
                        with:
                          repository: other/tools
                          path: vendor-tools
                      - uses: ./local
                      - uses: ./vendor-tools/action
            "#},
            RULE
        )
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect::<Vec<_>>(),
        expected: [("workspace-path-without-a-known-checkout", "./vendor-tools/action")]
    );
}

#[test]
fn a_checkout_under_success_or_a_truthy_constant_is_a_known_checkout() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            include_str!("fixtures/workspace-paths-after-checkouts-with-constant-conditions-workflow.yml"),
            RULE
        )
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect::<Vec<_>>(),
        expected: [
            ("workspace-path-without-a-known-checkout", "./after-falsy-constant"),
            ("workspace-path-without-a-known-checkout", "./after-runtime-condition"),
        ]
    );
}

#[test]
fn a_checkout_input_written_as_a_constant_expression_reads_as_its_value() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            include_str!("fixtures/workspace-paths-after-checkouts-with-constant-inputs-workflow.yml"),
            RULE
        )
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect::<Vec<_>>(),
        expected: [
            ("workspace-path-without-a-known-checkout", "./after-constant-branch"),
            ("workspace-path-without-a-known-checkout", "./after-runtime-ref"),
        ]
    );
}

#[test]
fn a_background_checkout_counts_only_after_a_wait_for_it() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            include_str!("fixtures/workspace-paths-after-background-checkouts-workflow.yml"),
            RULE
        )
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect::<Vec<_>>(),
        expected: [
            ("workspace-path-without-a-known-checkout", "./unwaited"),
            ("workspace-path-without-a-known-checkout", "./after-another-wait"),
        ]
    );
}

fn help_and_fixed_text_after_the_checkouts(checkouts: &[&str]) -> (Option<String>, Vec<String>) {
    let checkouts: String = checkouts
        .iter()
        .map(|checkout| format!("      - {checkout}\n"))
        .collect();
    help_and_fixed_text_of(&formatdoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
        {checkouts}      - uses: ./src/local
    "#})
}

fn help_and_fixed_text_of(workflow: &str) -> (Option<String>, Vec<String>) {
    let project_with_text = |text: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", text);
        if text.contains("./src/local") {
            fixture.record_nothing_found("./src/local");
        }
        fixture.build()
    };
    let help = findings(&project_with_text(workflow), RULE)
        .into_iter()
        .find_map(|finding| finding.help);
    let fixed = applied_fixes("workflow.yml", workflow, project_with_text, RULE)
        .into_iter()
        .map(|applied| {
            applied
                .fixed_text
                .lines()
                .last()
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
        .collect();
    (help, fixed)
}

#[test]
fn a_workspace_path_under_the_directory_of_a_checkout_of_this_repository_maps_to_the_repository() {
    let mapped = || {
        (
            Some(
                "write \"$/local\" to run the action from this repository at the revision of the run"
                    .to_owned(),
            ),
            vec!["- uses: $/local".to_owned()],
        )
    };
    let unmapped = || {
        (
            Some("write \"$/\" and the directory of the action in this repository".to_owned()),
            Vec::new(),
        )
    };
    let checkout_into =
        |path: &str| format!("{{uses: actions/checkout@v6, with: {{path: {path}}}}}");
    similar_asserts::assert_eq!(
        actual: [
            vec![checkout_into("src")],
            vec![checkout_into("./src/")],
            vec![checkout_into("src, repository: other/repository")],
            vec![checkout_into("src, ref: v1")],
            vec![checkout_into("'${{ github.sha }}'")],
            vec![checkout_into("../src")],
            vec![format!("{{if: github.event_name == 'push', {}", &checkout_into("src")[1..])],
            vec![checkout_into("src"), checkout_into("src, repository: other/repository")],
            vec![
                checkout_into("src"),
                format!("{{if: false, {}", &checkout_into("other")[1..]),
            ],
        ]
        .map(|checkouts| {
            help_and_fixed_text_after_the_checkouts(
                &checkouts.iter().map(String::as_str).collect::<Vec<_>>(),
            )
        }),
        expected: [
            mapped(),
            mapped(),
            unmapped(),
            unmapped(),
            unmapped(),
            unmapped(),
            unmapped(),
            unmapped(),
            mapped(),
        ]
    );
}

#[test]
fn a_checkout_in_a_job_under_a_constant_false_condition_maps_no_workspace_path() {
    similar_asserts::assert_eq!(
        actual: help_and_fixed_text_of(indoc! {r#"
            on: push
            jobs:
              test:
                if: false
                runs-on: ubuntu-latest
                steps:
                  - {uses: actions/checkout@v6, with: {path: src}}
                  - uses: ./src/local
        "#}),
        expected: (
            Some("write \"$/\" and the directory of the action in this repository".to_owned()),
            Vec::new(),
        )
    );
}

fn texts_of(findings: &[Finding]) -> Vec<&str> {
    findings
        .iter()
        .map(|finding| finding.text.as_str())
        .collect()
}

#[test]
fn a_workspace_path_shared_with_another_field_through_an_anchor_offers_no_fix() {
    let uses_reads_the_anchor = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: self-hosted
            steps:
              - run: echo ok
                working-directory: &src ./local
              - uses: *src
    "#};
    let uses_holds_the_anchor = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: self-hosted
            steps:
              - uses: &src ./local
              - run: echo ok
                working-directory: *src
    "#};
    similar_asserts::assert_eq!(
        actual: [
            texts_of(&workflow_findings(uses_reads_the_anchor, RULE)),
            texts_of(&workflow_findings(uses_holds_the_anchor, RULE)),
        ],
        expected: [vec!["&src ./local"], vec!["&src ./local"]]
    );
    similar_asserts::assert_eq!(
        actual: [
            applied_workflow_fixes(uses_reads_the_anchor, RULE),
            applied_workflow_fixes(uses_holds_the_anchor, RULE),
        ],
        expected: [Vec::new(), Vec::new()]
    );
}

#[test]
fn a_workspace_path_before_any_checkout_offers_no_fix_when_the_repository_lacks_the_path() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: ./gone
    "#};
    let project_with_text = |text: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", text);
        fixture.record_nothing_found("./gone");
        fixture.build()
    };
    similar_asserts::assert_eq!(
        actual: findings(&project_with_text(workflow), "missing-local-action")
            .iter()
            .map(|finding| (finding.code.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [(
            "local-action-before-checkout",
            Some("check out the repository first"),
        )]
    );
    similar_asserts::assert_eq!(
        actual: applied_fixes("workflow.yml", workflow, project_with_text, "missing-local-action"),
        expected: []
    );
}

/// GitHub ran `wait: CHECKOUT` after `id: checkout`, and the wait returned at once: run
/// 49961001182.
#[test]
fn a_wait_in_another_case_than_the_checkout_id_waits_for_no_checkout_in_either_rule() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - id: checkout
                uses: actions/checkout@v6
                background: true
              - wait: CHECKOUT
              - uses: ./local
    "#};
    similar_asserts::assert_eq!(
        actual: [
            texts_of(&workflow_findings(workflow, "parallel-steps")),
            texts_of(&workflow_findings(workflow, RULE)),
        ],
        expected: [vec!["CHECKOUT"], vec!["./local"]]
    );
}
