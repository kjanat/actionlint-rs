use crate::common::{ProjectFixture, findings, texts, workflow_findings};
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
    assert_eq!(
        parallel_findings(include_str!(
            "testdata/parallel_steps/err-parallel_step_refs.yaml"
        )),
        owned(&[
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
            ("reference-to-unknown-step", "parallel-child"),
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
    assert_eq!(
        findings
            .iter()
            .map(|finding| (
                finding.code.as_str(),
                finding.message.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        [(
            "background-inside-parallel-group",
            "background has no effect on a step in a parallel group, because GitHub Actions runs every step of the group in the background",
            None
        )]
    );
}

#[test]
fn parallel_steps_reports_wait_all_false_from_the_go_fixture() {
    let findings = parallel_findings(include_str!(
        "testdata/parallel_steps/err-parallel_steps.yaml"
    ));
    assert!(
        findings.contains(&("wait-all-set-to-false".to_owned(), "false".to_owned())),
        "{findings:?}"
    );
}

#[test]
fn parallel_steps_accepts_the_reference_fixtures() {
    let language_services =
        include_str!("testdata/parallel_steps/languageservices-background-steps.yml")
            .split(indoc! {r#"

                ---
            "#})
            .nth(1)
            .unwrap();
    assert_eq!(parallel_findings(language_services), []);
    assert_eq!(
        parallel_findings(include_str!(
            "testdata/parallel_steps/ok-parallel_step_refs.yaml"
        )),
        owned(&[
            ("reference-to-step-not-in-background", "maybe"),
            ("reference-to-step-not-in-background", "maybe"),
        ])
    );
    assert_eq!(
        parallel_findings(include_str!(
            "testdata/parallel_steps/ok-parallel_steps.yaml"
        )),
        []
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
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        findings[1].message,
        "wait refers to \"__internal\", and GitHub Actions reserves step IDs that start with \"__\""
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
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "reference-to-unknown-step", "missing")]
    );
    assert_eq!(
        findings[0].message,
        "wait refers to \"missing\", and no earlier step of this step list has that ID, so GitHub Actions rejects the workflow"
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
    let syntax = workflow_findings(workflow, "expression-syntax");
    assert_eq!(
        texts(&syntax),
        [
            ("workflow.yml", "invalid-syntax", ""),
            ("workflow.yml", "invalid-syntax", ""),
            ("workflow.yml", "invalid-syntax", ""),
        ]
    );
    assert_eq!(syntax[1].message, syntax[0].message);
    assert_eq!(syntax[2].message, syntax[0].message);
    assert_eq!(workflow_findings(workflow, "context-availability"), []);
    assert_eq!(parallel_findings(workflow), []);
}
