use crate::common::{ProjectFixture, findings, manifest_findings, texts, workflow_findings};
use indoc::{formatdoc, indoc};

const RULE: &str = "shell-name";

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: self-hosted
                steps:
                  - run: echo
                    shell: dash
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
                  shell: dash
        "#},
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "unknown-shell-name", "dash"),
            ("action.yml", "unknown-shell-name", "dash"),
        ]
    );
    for finding in &findings {
        assert_eq!(finding.message, "shell \"dash\" is not a built-in shell");
        assert_eq!(
            finding.help.as_deref(),
            Some(
                "use one of \"bash\", \"cmd\", \"powershell\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path"
            )
        );
    }
}

#[test]
fn shell_name_validation_example_from_the_go_implementation() {
    let findings = workflow_findings(
        include_str!("testdata/shell_name/shell_name_validation.yaml"),
        RULE,
    );
    let wordings: Vec<(&str, Option<&str>)> = findings
        .iter()
        .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
        .collect();
    let mac_os_or_linux = Some(
        "use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path",
    );
    assert_eq!(
        wordings,
        [
            (
                "shell \"dash\" is not a built-in shell on macOS or Linux",
                mac_os_or_linux
            ),
            (
                "shell \"powershell\" is not a built-in shell on macOS or Linux",
                mac_os_or_linux
            ),
            (
                "shell \"fish\" is not a built-in shell on macOS or Linux",
                mac_os_or_linux
            ),
            (
                "shell \"sh\" is not a built-in shell on Windows",
                Some(
                    "use one of \"bash\", \"cmd\", \"powershell\", \"pwsh\", \"python\" or a command with {0} for the script path"
                )
            ),
        ]
    );
}

#[test]
fn workflow_defaults_are_checked_without_a_platform() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            defaults:
              run:
                shell: fish
            jobs:
              test:
                runs-on: windows-latest
                defaults:
                  run:
                    shell: cmd
                steps:
                  - run: echo
        "#},
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "unknown-shell-name", "fish")]
    );
}

#[test]
fn arguments_need_the_script_path_placeholder() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
                    shell: bash -e
                  - run: echo
                    shell: bash -e {0}
                  - run: echo
                    shell: perl {0}
                  - run: echo
                    shell: 'bash '
        "#},
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [(
            "workflow.yml",
            "shell-arguments-without-script-placeholder",
            "bash -e"
        )]
    );
    assert_eq!(
        findings[0].message,
        "shell \"bash -e\" passes arguments to \"bash\" without {0}, the placeholder for the script path"
    );
}

#[test]
fn a_bare_placeholder_is_not_a_shell() {
    let findings = manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: '{0}'
        "#},
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [("action.yml", "unknown-shell-name", "'{0}'")]
    );
}

#[test]
fn names_compare_without_ascii_case_and_expressions_are_skipped() {
    let findings = manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: BASH
                - run: echo
                  shell: ${{ inputs.shell }}
        "#},
        RULE,
    );
    assert_eq!(findings, []);
}

#[test]
fn composite_steps_take_the_platform_of_their_caller() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: windows-2022
                steps:
                  - uses: ./local
        "#},
    );
    let caller = fixture.caller_steps(workflow, "./local")[0];
    fixture.manifest_called_by(
        "local/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: sh
        "#},
        caller,
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [("local/action.yml", "unknown-shell-name", "sh")]
    );
    assert_eq!(
        findings[0].message,
        "shell \"sh\" is not a built-in shell on Windows"
    );
}

#[test]
fn platforms_come_from_runner_labels() {
    let shell_on = |runs_on: &str| {
        workflow_findings(
            &formatdoc!(
                r#"
                    on: push
                    jobs:
                      test:
                        runs-on: {runs_on}
                        steps:
                          - run: echo
                            shell: cmd
                "#
            ),
            RULE,
        )
        .len()
    };
    assert_eq!(shell_on("xcode-27"), 1);
    assert_eq!(shell_on("Xcode-27"), 1);
    assert_eq!(shell_on("[self-hosted, linux]"), 1);
    assert_eq!(shell_on("[self-hosted, macos, x64]"), 1);
    assert_eq!(shell_on("windows-latest"), 0);
    assert_eq!(shell_on("buildkite-windows"), 0);
    assert_eq!(shell_on("[ubuntu-latest, windows]"), 0);
    assert_eq!(shell_on("[linux, ubuntu-latest]"), 1);
    assert_eq!(shell_on("${{ matrix.os }}"), 0);
    assert_eq!(shell_on("{group: linux-runners, labels: [linux]}"), 1);
    assert_eq!(shell_on("{group: runners}"), 0);
}
