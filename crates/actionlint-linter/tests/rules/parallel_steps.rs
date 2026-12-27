use crate::common::ProjectFixture;
use crate::common::applied_fix;
use crate::common::applied_workflow_fixes;
use crate::common::findings;
use crate::common::texts;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
use indoc::formatdoc;
use indoc::indoc;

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
        expected: "Job \"first\" has no step with id: missing"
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
                "wait: CHECKOUT doesn't wait for id: checkout, because the case differs. Use wait: checkout",
                None,
            ),
            (
                "reference-to-unknown-step",
                "elsewhere",
                "Job \"test\" has no step with id: elsewhere",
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

fn messages_of_steps(steps: &str) -> Vec<String> {
    let text = formatdoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps: [{steps}]
    "#};
    workflow_findings(&text, "parallel-steps")
        .into_iter()
        .map(|finding| {
            similar_asserts::assert_eq!(actual: finding.help, expected: None);
            finding.message
        })
        .collect()
}

#[test]
fn a_reference_to_a_step_says_what_to_change() {
    let background = "{id: build, run: make, background: true}";
    let foreground = "{id: build, run: make}";
    let group = "parallel: [{id: build, run: make}, {run: make lint}]";
    for (steps, message) in [
        (
            format!("{{wait: build}}, {background}"),
            "Move the wait step below id: build",
        ),
        (
            format!("{{wait: Build}}, {background}"),
            "Move the wait step below id: build and use wait: build",
        ),
        (
            format!("{{cancel: Build}}, {background}"),
            "Move the cancel step below id: build and use cancel: build",
        ),
        (
            format!(
                "{{id: lint, run: make lint, background: true}}, {{wait: [lint, Build]}}, {background}"
            ),
            r#"Move the wait step below id: build and change "Build" to "build""#,
        ),
        (
            format!("{{wait: Build}}, {foreground}"),
            "Move the wait step below id: build, add background: true to that step and use wait: build",
        ),
        (
            format!("{{wait: build}}, {{{group}}}"),
            "id: build is in a later parallel group, and the job already waits for that group. Remove the wait step",
        ),
        (
            format!("{background}, {{wait: Build}}"),
            "wait: Build doesn't wait for id: build, because the case differs. Use wait: build",
        ),
        (
            format!("{background}, {{cancel: Build}}"),
            "cancel: Build doesn't cancel id: build, because the case differs. Use cancel: build",
        ),
        (
            format!("{background}, {{wait: buil}}"),
            r#"Did you mean wait: build? Job "test" has no step with id: buil"#,
        ),
        (
            format!(
                "{background}, {{id: lint, run: make lint, background: true}}, {{wait: [lint, buil]}}"
            ),
            r#"Did you mean "build"? Job "test" has no step with id: buil"#,
        ),
        (
            format!("{background}, {{wait: compile}}"),
            r#"Job "test" has no step with id: compile"#,
        ),
        (
            format!("{foreground}, {{wait: build}}"),
            "wait: build does nothing, because id: build has already finished. Add background: true to that step or remove the wait step",
        ),
        (
            format!("{{{group}}}, {{cancel: build}}"),
            "cancel: build does nothing, because the parallel group with id: build has already finished. Remove the cancel step",
        ),
        (
            format!(
                "{foreground}, {{id: lint, run: make lint, background: true}}, {{wait: [lint, build]}}"
            ),
            r#"wait: build does nothing, because id: build has already finished. Add background: true to that step or remove "build" from wait"#,
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: messages_of_steps(&steps),
            expected: [message.to_owned()],
            "{steps}"
        );
    }
}

#[test]
fn a_wait_target_in_another_case_is_renamed_after_review() {
    let workflow = |wait: &str| workflow_with_background_steps_and_wait("server", "client", wait);
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow("Server"), "parallel-steps"),
        expected: [applied_fix(
            r#"Rename "Server" to "server""#,
            FixApplicability::NeedsReview,
            &workflow("server"),
            &[]
        )]
    );
}
