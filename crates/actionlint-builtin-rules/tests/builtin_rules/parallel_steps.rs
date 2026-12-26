use crate::common::{
    ProjectFixture, applied_fix, applied_workflow_fixes, findings, texts, workflow_findings,
};
use actionlint_diagnostic::FixApplicability;
use indoc::{formatdoc, indoc};

fn parallel_findings(text: &str) -> Vec<(String, String)> {
    workflow_findings(text, "parallel-steps")
        .into_iter()
        .map(|finding| (finding.code, finding.text))
        .collect()
}

fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(code, text)| ((*code).to_owned(), (*text).to_owned()))
        .collect()
}

#[test]
fn parallel_steps_reports_the_go_reference_fixture() {
    similar_asserts::assert_eq!(
        actual: parallel_findings(include_str!(
            "testdata/parallel_steps/err-parallel_step_refs.yaml"
        )),
        expected: owned(&[
            ("reference-to-unknown-step", "typo"),
            ("reference-to-step-not-in-background", "regular"),
            ("reference-to-unknown-step", "later"),
            ("background-inside-parallel-group", "true"),
            ("wait-or-cancel-inside-parallel-group", "wait: nope"),
            ("wait-or-cancel-inside-parallel-group", "wait-all:"),
            ("wait-or-cancel-inside-parallel-group", "cancel: nope"),
            (
                "nested-parallel-group",
                indoc! {r#"
                    parallel:
                                  - run: echo nested"#}
            ),
            ("reference-to-step-not-in-background", "parallel-child"),
        ])
    );
}

#[test]
fn background_inside_a_parallel_group_is_information_about_a_setting_without_effect() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              probe:
                runs-on: ubuntu-slim
                steps:
                  - parallel:
                      - run: echo first
                        background: true
                      - run: echo second
        "#},
        "parallel-steps",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.code.as_str(),
                finding.message.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        expected: [(
            "background-inside-parallel-group",
            "steps in a parallel group already run in the background",
            None
        )]
    );
}

#[test]
fn parallel_steps_reports_unknown_targets_and_wait_all_false_in_the_go_fixture() {
    similar_asserts::assert_eq!(
        actual: parallel_findings(include_str!(
            "testdata/parallel_steps/err-parallel_steps.yaml"
        )),
        expected: owned(&[
            ("reference-to-unknown-step", "build"),
            ("reference-to-unknown-step", "build"),
            ("wait-all-set-to-false", "false"),
        ])
    );
}

#[test]
fn parallel_steps_accepts_the_language_service_and_go_parallel_step_fixtures() {
    let language_services =
        include_str!("testdata/parallel_steps/languageservices-background-steps.yml")
            .split(indoc! {r#"

                ---
            "#})
            .nth(1)
            .unwrap();
    similar_asserts::assert_eq!(
        actual: [
            parallel_findings(language_services),
            parallel_findings(include_str!(
                "testdata/parallel_steps/ok-parallel_steps.yaml"
            )),
        ],
        expected: [vec![], vec![]]
    );
}

/// GitHub rejects a workflow file with an expression in `background` at load, and the Go
/// implementation accepts its fixture `ok/parallel_step_refs.yaml` with one.
///
/// ```yaml
/// - id: maybe
///   run: sleep 1
///   background: ${{ github.event_name == 'push' }}
/// ```
#[test]
fn an_expression_in_background_is_rejected_and_makes_no_background_step_unlike_go() {
    let fixture = include_str!("testdata/parallel_steps/ok-parallel_step_refs.yaml");
    similar_asserts::assert_eq!(
        actual: [
            workflow_findings(fixture, "syntax-check")
                .into_iter()
                .map(|finding| (finding.code, finding.text))
                .collect::<Vec<_>>(),
            parallel_findings(fixture),
        ],
        expected: [
            owned(&[(
                "expression-not-allowed",
                "${{ github.event_name == 'push' }}"
            )]),
            owned(&[
                ("reference-to-step-not-in-background", "maybe"),
                ("reference-to-step-not-in-background", "maybe"),
            ]),
        ]
    );
}

#[test]
fn parallel_steps_checks_reserved_and_own_ids() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - id: plain
                    run: echo a
                  - wait: plain
                  - wait: __internal
                  - id: Self
                    cancel: self
                  - wait-all: true
        "#},
        "parallel-steps",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "reference-to-step-not-in-background",
                "plain"
            ),
            (
                "workflow.yml",
                "reference-to-reserved-step-id",
                "__internal"
            ),
            ("workflow.yml", "step-references-itself", "self"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[1].message,
        expected: "wait can't use \"__internal\", ids starting with \"__\" are reserved"
    );
}

#[test]
fn parallel_steps_runs_on_every_job_and_composite_steps_have_no_background_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              first:
                runs-on: ubuntu-latest
                steps:
                  - wait: missing
              second:
                runs-on: ubuntu-latest
                steps:
                  - id: server
                    run: echo
                    background: true
                  - cancel: server
              call:
                uses: ./.github/workflows/called.yml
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
                - run: echo
                  shell: bash
        "#},
    );
    let findings = findings(&fixture.build(), "parallel-steps");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "reference-to-unknown-step", "missing")]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "no earlier step has the id \"missing\""
    );
}

#[test]
fn expression_rules_check_wait_and_cancel_targets_like_a_step_name() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - id: server
                run: sleep 1
                background: true
              - name: ${{ github. }}
                run: echo
              - wait: ${{ github. }}
              - cancel: step-${{ github. }}
              - wait: ${{ github.run_id }}
              - cancel: ${{ secrets.STEP }}
    "#};
    let property_name_missing = (
        "invalid-syntax".to_owned(),
        "a name is missing after \".\"".to_owned(),
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(workflow, "expression-syntax")
            .into_iter()
            .map(|finding| (finding.code, finding.message))
            .collect::<Vec<_>>(),
        expected: vec![property_name_missing; 3]
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(workflow, "context-availability"),
        expected: []
    );
    similar_asserts::assert_eq!(actual: parallel_findings(workflow), expected: []);
}

fn workflow_with_background_steps_and_wait(first: &str, second: &str, wait: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - id: {first}
                run: echo
                background: true
              - id: {second}
                run: echo
                background: true
              - wait: [{wait}]
    "#}
}

#[test]
fn a_wait_target_one_edit_from_an_earlier_background_step_is_renamed_after_review() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            &workflow_with_background_steps_and_wait("server", "client", "sever"),
            "parallel-steps"
        ),
        expected: [applied_fix(
            r#"Rename "sever" to "server""#,
            FixApplicability::NeedsReview,
            &workflow_with_background_steps_and_wait("server", "client", "server"),
            &[]
        )]
    );
}

#[test]
fn a_wait_target_that_is_the_id_of_a_later_step_gets_no_rename() {
    let text = include_str!("fixtures/wait-target-of-a-later-step-workflow.yml");
    similar_asserts::assert_eq!(
        actual: parallel_findings(text),
        expected: owned(&[("reference-to-unknown-step", "start_server")])
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(text, "parallel-steps"), expected: []);
}

#[test]
fn a_wait_target_equally_close_to_two_background_steps_gets_no_rename() {
    let text = workflow_with_background_steps_and_wait("build-a", "build-b", "build-c");
    similar_asserts::assert_eq!(
        actual: parallel_findings(&text),
        expected: owned(&[("reference-to-unknown-step", "build-c")])
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&text, "parallel-steps"), expected: []);
}

/// GitHub ran `wait: CHECKOUT` after `id: checkout`, and the wait returned at once: run
/// 49961001182. A target that matches no step ID in any case stays an unknown step.
#[test]
fn a_wait_target_in_another_case_than_a_step_id_waits_for_nothing_and_github_loads_it() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - id: checkout
                    run: sleep 5
                    background: true
                  - wait: CHECKOUT
                  - wait: elsewhere
        "#},
        "parallel-steps",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        expected: [
            (
                "reference-to-step-not-in-background",
                "CHECKOUT",
                "no earlier step has the id \"CHECKOUT\", but one has \"checkout\"",
                None,
            ),
            (
                "reference-to-unknown-step",
                "elsewhere",
                "no earlier step has the id \"elsewhere\"",
                None,
            ),
        ]
    );
}

/// GitHub ran `wait: inner` and `cancel: inner` after a parallel group whose child has
/// `id: inner`, and neither did anything: runs 49962079822 and 49962079790.
#[test]
fn a_wait_or_cancel_of_a_parallel_group_child_refers_to_a_step_not_in_the_background() {
    similar_asserts::assert_eq!(
        actual: parallel_findings(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - parallel:
                      - id: inner
                        run: sleep 10
                      - run: echo sibling
                  - wait: inner
                  - cancel: INNER
                  - wait: elsewhere
        "#}),
        expected: owned(&[
            ("reference-to-step-not-in-background", "inner"),
            ("reference-to-step-not-in-background", "INNER"),
            ("reference-to-unknown-step", "elsewhere"),
        ])
    );
}

#[test]
fn a_wait_for_a_step_that_already_finished_says_why_there_is_nothing_to_wait_for() {
    let message_and_help = |earlier: &str| {
        let text = formatdoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - {earlier}
                  - wait: build
        "#};
        workflow_findings(&text, "parallel-steps")
            .into_iter()
            .map(|finding| (finding.message, finding.help))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [
            message_and_help("{id: build, run: make}"),
            message_and_help("parallel: [{id: build, run: make}, {run: make lint}]"),
        ],
        expected: [
            vec![(
                r#"step "build" doesn't run in the background, so there is nothing to wait for"#.to_owned(),
                Some(r#"set background: true on step "build""#.to_owned())
            )],
            vec![(
                r#"the parallel group of step "build" is already done here, so there is nothing to wait for"#
                    .to_owned(),
                None
            )],
        ]
    );
}
