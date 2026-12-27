use indoc::formatdoc;
use indoc::indoc;

use crate::OwnedFindingTexts;
use crate::ProjectFixture;
use crate::SkippedNote;
use crate::note;
use crate::owned_texts;
use crate::rule_findings;
use crate::rule_workflow_findings;
use crate::skipped_notes_for_rule;

const RULE: &str = "rshellcheck:errexit-status";

const MAKE_THEN_READ: &str = indoc! {r#"
    make
    echo "$?"
"#};

#[test]
fn go_fixture_reports_status_read_after_errexit_command() {
    let findings = rule_workflow_findings(
        RULE,
        include_str!(
            "../../../../tests/fixtures/go-codes/errexit-status/status-read-after-errexit-command.yml"
        ),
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
        expected: [(
            "status-read-after-errexit-command",
            "$?",
            "errexit ends the script when the command before this read fails, so \"$?\" reads 0 every time",
            Some("test the command in an if condition, or capture its status with || status=$?"),
        )]
    );
}

fn reads_under_shell(shell: &str, script: &str) -> OwnedFindingTexts {
    let indented: String = script
        .lines()
        .map(|line| format!("          {line}\n"))
        .collect();
    let workflow = formatdoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - shell: {shell}
                run: |
        {indented}"#};
    owned_texts(&rule_workflow_findings(RULE, &workflow))
}

fn exit_status_parameter_read(document: &str) -> OwnedFindingTexts {
    vec![(
        document.to_owned(),
        "status-read-after-errexit-command".to_owned(),
        "$?".to_owned(),
    )]
}

#[test]
fn reads_after_ignored_or_absent_errexit_stay_unreported() {
    let cases = [
        (
            "bash",
            indoc! {r#"
                make
                echo '${{ inputs.text }}' "$?"
            "#},
        ),
        ("bash {0}", MAKE_THEN_READ),
        ("sh {0}", MAKE_THEN_READ),
        ("bash -n -e {0}", MAKE_THEN_READ),
    ];
    let actual: Vec<(&str, &str, OwnedFindingTexts)> = cases
        .iter()
        .map(|(shell, script)| (*shell, *script, reads_under_shell(shell, script)))
        .collect();
    let expected: Vec<(&str, &str, OwnedFindingTexts)> = cases
        .iter()
        .map(|(shell, script)| (*shell, *script, Vec::new()))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn rule_reports_read_after_errexit_command() {
    let shells = ["bash -e {0}", "sh"];
    let actual: Vec<(&str, OwnedFindingTexts)> = shells
        .iter()
        .map(|shell| (*shell, reads_under_shell(shell, MAKE_THEN_READ)))
        .collect();
    let expected: Vec<(&str, OwnedFindingTexts)> = shells
        .iter()
        .map(|shell| (*shell, exit_status_parameter_read("workflow.yml")))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn job_workflow_runner_or_composite_shell_decides_errexit() {
    let workflow_case = |workflow: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", workflow);
        let project = fixture.build();
        (
            owned_texts(&rule_findings(RULE, &project)),
            skipped_notes_for_rule(&project, RULE),
        )
    };
    let composite_case = {
        let mut fixture = ProjectFixture::new();
        fixture.manifest(
            "action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - shell: bash
                      run: |
                        make
                        echo "$?"
            "#},
        );
        let project = fixture.build();
        (
            owned_texts(&rule_findings(RULE, &project)),
            skipped_notes_for_rule(&project, RULE),
        )
    };
    let actual: Vec<(&str, (OwnedFindingTexts, Vec<SkippedNote>))> = vec![
        (
            "job defaults shell sh",
            workflow_case(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    defaults:
                      run:
                        shell: sh
                    steps:
                      - run: |
                          make
                          echo "$?"
            "#}),
        ),
        (
            "workflow defaults shell bash {0}",
            workflow_case(indoc! {r#"
                on: push
                defaults:
                  run:
                    shell: bash {0}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: |
                          make
                          echo "$?"
            "#}),
        ),
        (
            "linux runner default",
            workflow_case(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: |
                          make
                          echo "$?"
            "#}),
        ),
        (
            "windows runner default",
            workflow_case(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: windows-latest
                    steps:
                      - run: |
                          make
                          echo "$?"
            "#}),
        ),
        ("composite step shell bash", composite_case),
    ];
    let expected: Vec<(&str, (OwnedFindingTexts, Vec<SkippedNote>))> = vec![
        (
            "job defaults shell sh",
            (exit_status_parameter_read("workflow.yml"), Vec::new()),
        ),
        ("workflow defaults shell bash {0}", (Vec::new(), Vec::new())),
        (
            "linux runner default",
            (exit_status_parameter_read("workflow.yml"), Vec::new()),
        ),
        ("windows runner default", (Vec::new(), Vec::new())),
        (
            "composite step shell bash",
            (exit_status_parameter_read("action.yml"), Vec::new()),
        ),
    ];
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn rule_notes_unreadable_scripts_as_unevaluated() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: make; echo $?
                    shell: sh -o pipefail {0}
                  - run: echo "unterminated
        "#},
    );
    similar_asserts::assert_eq!(
        actual: skipped_notes_for_rule(&fixture.build(), RULE),
        expected: vec![
            note(
                "cannot check the run scripts under shell \"sh -o pipefail {0}\", whose options lie outside the known options of that shell",
                "workflow.yml",
                &[indoc! {r#"
                    run: make; echo $?
                            shell: sh -o pipefail {0}"#}],
            ),
            note(
                "cannot check a run script that fails to parse: this double quote is never closed, bash stops here",
                "workflow.yml",
                &["run: echo \"unterminated"],
            ),
        ]
    );
}
