use crate::common::{ProjectFixture, findings, manifest_findings, texts, workflow_findings};

const RULE: &str = "shell-name";

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: self-hosted\n    steps:\n      - run: echo\n        shell: dash\n",
    );
    fixture.manifest(
        "action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: dash\n",
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "unknown-shell-name", "dash"),
            ("action.yml", "unknown-shell-name", "dash"),
        ]
    );
    let expected = "shell \"dash\" is not a built-in shell; use one of \"bash\", \"cmd\", \"powershell\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path";
    assert_eq!(findings[0].message, expected);
    assert_eq!(findings[1].message, expected);
}

#[test]
fn shell_name_validation_example_from_the_go_implementation() {
    let findings = workflow_findings(
        include_str!("testdata/shell_name/shell_name_validation.yaml"),
        RULE,
    );
    let messages: Vec<&str> = findings
        .iter()
        .map(|finding| finding.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "shell \"dash\" is not a built-in shell on macOS or Linux; use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path",
            "shell \"powershell\" is not a built-in shell on macOS or Linux; use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path",
            "shell \"fish\" is not a built-in shell on macOS or Linux; use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path",
            "shell \"sh\" is not a built-in shell on Windows; use one of \"bash\", \"cmd\", \"powershell\", \"pwsh\", \"python\" or a command with {0} for the script path",
        ]
    );
}

#[test]
fn workflow_defaults_are_checked_without_a_platform() {
    let findings = workflow_findings(
        "on: push\ndefaults:\n  run:\n    shell: fish\njobs:\n  test:\n    runs-on: windows-latest\n    defaults:\n      run:\n        shell: cmd\n    steps:\n      - run: echo\n",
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
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n        shell: bash -e\n      - run: echo\n        shell: bash -e {0}\n      - run: echo\n        shell: perl {0}\n      - run: echo\n        shell: 'bash '\n",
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
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: '{0}'\n",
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
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: BASH\n    - run: echo\n      shell: ${{ inputs.shell }}\n",
        RULE,
    );
    assert_eq!(findings, []);
}

#[test]
fn composite_steps_take_the_platform_of_their_caller() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: windows-2022\n    steps:\n      - uses: ./local\n",
    );
    let caller = fixture.caller_steps(workflow, "./local")[0];
    fixture.manifest_called_by(
        "local/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: sh\n",
        caller,
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [("local/action.yml", "unknown-shell-name", "sh")]
    );
    assert!(findings[0].message.contains(" on Windows;"));
}

#[test]
fn platforms_come_from_runner_labels() {
    let shell_on = |runs_on: &str| {
        workflow_findings(
            &format!(
                "on: push\njobs:\n  test:\n    runs-on: {runs_on}\n    steps:\n      - run: echo\n        shell: cmd\n"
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
