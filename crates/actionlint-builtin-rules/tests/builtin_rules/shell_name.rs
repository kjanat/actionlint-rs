use crate::common::{
    OwnedFindingTexts, ProjectFixture, applied_fix, applied_workflow_fixes, findings,
    manifest_findings, owned_texts, texts, workflow_findings,
};
use actionlint_diagnostic::FixApplicability;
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "unknown-shell-name", "dash"),
            ("action.yml", "unknown-shell-name", "dash"),
        ]
    );
    for finding in &findings {
        similar_asserts::assert_eq!(actual: finding.message, expected: "shell \"dash\" is not a built-in shell");
        similar_asserts::assert_eq!(
            actual: finding.help.as_deref(),
            expected: Some(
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
    similar_asserts::assert_eq!(
        actual: wordings,
        expected: [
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "unknown-shell-name", "fish")]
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            "workflow.yml",
            "shell-arguments-without-script-placeholder",
            "bash -e"
        )]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "shell \"bash -e\" passes arguments to \"bash\" without {0}, the placeholder for the script path"
    );
}

#[test]
fn a_dash_before_a_set_option_name_is_reported_at_the_word_on_every_shell_site() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            defaults:
              run:
                shell: bash -euo -pipefail {0}
            jobs:
              test:
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: bash -euo -pipefail {0}
                steps:
                  - run: echo
                    shell: "bash -euo -pipefail {0}"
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
                  shell: bash -euo -pipefail {0}
        "#},
    );
    let findings = findings(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "invalid-shell-option-value", "-pipefail"),
            ("workflow.yml", "invalid-shell-option-value", "-pipefail"),
            ("workflow.yml", "invalid-shell-option-value", "-pipefail"),
            ("action.yml", "invalid-shell-option-value", "-pipefail"),
        ]
    );
    for finding in &findings {
        similar_asserts::assert_eq!(actual: finding.message, expected: "\"-pipefail\" is not a set option of bash");
        similar_asserts::assert_eq!(actual: finding.help.as_deref(), expected: Some("write -o pipefail"));
    }
}

#[test]
fn bash_arguments_that_stop_bash_before_the_script_are_reported() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
                    shell: bash --frobnicate {0}
                  - run: echo
                    shell: bash --nrc {0}
                  - run: echo
                    shell: bash -ez {0}
                  - run: echo
                    shell: bash -O extglobb {0}
                  - run: echo
                    shell: bash -o made-up-option {0}
                  - run: echo
                    shell: bash -e --norc {0}
                  - run: echo
                    shell: bash -euo pipefail {0}
                  - run: echo
                    shell: sh -o pipefail {0}
                  - run: echo
                    shell: bash --rcfile {0} -o
                  - run: echo
                    shell: bash --rcfile {0} +O
                  - run: echo
                    shell: bash -o {0}
                  - run: echo
                    shell: bash --init-file {0} --rcfile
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
                "unknown-shell-option",
                "--frobnicate",
                "\"--frobnicate\" is not an option of bash",
                Some("remove it, or use a long option that bash --help lists"),
            ),
            (
                "unknown-shell-option",
                "--nrc",
                "\"--nrc\" is not an option of bash",
                Some("write --norc"),
            ),
            (
                "unknown-shell-option",
                "-ez",
                "\"-z\" is not an option of bash",
                Some(
                    "use one of the single-letter options of bash: a, b, B, c, C, D, e, E, f, h, H, i, k, l, m, n, o, O, p, P, r, s, t, T, u, v, x"
                ),
            ),
            (
                "invalid-shell-option-value",
                "extglobb",
                "\"extglobb\" is not a shopt option of bash",
                Some("write -O extglob"),
            ),
            (
                "invalid-shell-option-value",
                "made-up-option",
                "\"made-up-option\" is not a set option of bash",
                Some("use a name that set -o lists in bash"),
            ),
            (
                "long-shell-option-after-short-option",
                "--norc",
                "bash reads \"--norc\" as an option only before the single-letter options",
                Some("move --norc before -e"),
            ),
            (
                "missing-shell-option-value",
                "-o",
                "bash lists its set options for \"-o\" without an option name and exits with status 0, so the step succeeds without running the script",
                Some("write a set option name after -o"),
            ),
            (
                "missing-shell-option-value",
                "+O",
                "bash lists its shopt options for \"+O\" without an option name and exits with status 0, so the step succeeds without running the script",
                Some("write a shopt option name after +O"),
            ),
            (
                "invalid-shell-option-value",
                "{0}",
                "\"{0}\" is not a set option of bash",
                Some("use a name that set -o lists in bash"),
            ),
            (
                "shell-option-without-its-file-name",
                "--rcfile",
                "option \"--rcfile\" of bash needs a file name",
                Some("write the file name after --rcfile"),
            ),
        ]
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("action.yml", "unknown-shell-name", "'{0}'")]
    );
}

#[test]
fn names_compare_without_ascii_case_without_a_known_caller_and_expressions_are_skipped() {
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
    similar_asserts::assert_eq!(actual: findings, expected: []);
}

/// GitHub failed a step with `shell: BASH` on ubuntu-slim with "BASH: command not found".
///
/// - [run 51735185031][uppercase-bash]
///
/// [uppercase-bash]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185031
#[test]
fn a_built_in_shell_name_in_another_case_is_unknown_on_a_linux_runner() {
    let workflow_on = |job: &str, shell: &str| {
        formatdoc! {r#"
            on: push
            jobs:
              test:
                {job}
                steps:
                  - run: echo
                    shell: {shell}
        "#}
    };
    let on_ubuntu_slim = workflow_on("runs-on: ubuntu-slim", "BASH");
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&on_ubuntu_slim, RULE),
        expected: [applied_fix(
            "Rename \"BASH\" to \"bash\"",
            FixApplicability::Safe,
            &workflow_on("runs-on: ubuntu-slim", "bash"),
            &[],
        )]
    );
    let reported_on = |job: &str| -> Vec<(String, Option<String>)> {
        workflow_findings(&workflow_on(job, "BASH"), RULE)
            .into_iter()
            .map(|finding| (finding.message, finding.help))
            .collect()
    };
    let unknown = vec![(
        "a Linux runner finds no program \"BASH\" and fails the step".to_owned(),
        Some("write bash".to_owned()),
    )];
    similar_asserts::assert_eq!(
        actual: [
            "runs-on: ubuntu-latest",
            "runs-on: [self-hosted, linux]",
            "runs-on: macos-latest",
            "runs-on: windows-latest",
            "runs-on: my-runner",
        ]
        .map(reported_on),
        expected: [unknown.clone(), unknown, Vec::new(), Vec::new(), Vec::new()]
    );
}

/// The runner looks up the text before the first space of a shell, and only then reads the
/// arguments.
///
/// - the lookup: [`ScriptHandler.cs`, lines 224 to 227][lookup]
/// - the check for `{0}`: [`ScriptHandler.cs`, line 243][placeholder]
///
/// [lookup]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/Handlers/ScriptHandler.cs#L224-L227
/// [placeholder]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/Handlers/ScriptHandler.cs#L243
#[test]
fn a_built_in_shell_name_in_another_case_before_arguments_is_unknown_on_a_linux_runner() {
    let reported = |workflow: &str| -> Vec<(String, String, Option<String>)> {
        workflow_findings(workflow, RULE)
            .into_iter()
            .map(|finding| (finding.text, finding.message, finding.help))
            .collect()
    };
    let without_a_program = |program: &str, help: &str| {
        vec![(
            program.to_owned(),
            format!("a Linux runner finds no program \"{program}\" and fails the step"),
            Some(help.to_owned()),
        )]
    };
    similar_asserts::assert_eq!(
        actual: [
            "BASH -e {0}",
            "BASH -e",
            "Bash --nrc {0}",
            "Cmd /C {0}",
            "bash -E {0}",
        ]
        .map(|shell| reported(&workflow_with_shell(shell))),
        expected: [
            without_a_program("BASH", "write bash"),
            without_a_program("BASH", "write bash"),
            without_a_program("Bash", "write bash"),
            without_a_program(
                "Cmd",
                "use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path",
            ),
            Vec::new(),
        ]
    );
    let workflow_default = |shell: &str| {
        formatdoc! {r#"
            on: push
            defaults: {{run: {{shell: "{shell}"}}}}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#}
    };
    for (written, fixed) in [
        (
            workflow_with_shell("BASH -e {0}"),
            workflow_with_shell("bash -e {0}"),
        ),
        (
            workflow_default("BASH -e {0}"),
            workflow_default("bash -e {0}"),
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&written, RULE),
            expected: [applied_fix(
                "Rename \"BASH\" to \"bash\"",
                FixApplicability::Safe,
                &fixed,
                &[],
            )]
        );
    }
}

#[test]
fn a_default_shell_in_another_case_is_unknown_on_the_linux_runner_of_its_job() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          on-the-runner:
            runs-on: ubuntu-latest
            defaults: {run: {shell: BASH}}
            steps:
              - run: echo
          in-a-container:
            runs-on: ubuntu-latest
            container: node:22
            defaults: {run: {shell: Bash}}
            steps:
              - run: echo
          without-a-step-under-it:
            runs-on: ubuntu-latest
            defaults: {run: {shell: Pwsh}}
            steps:
              - run: echo
                shell: sh
              - run: echo
                if: false
              - uses: actions/checkout@v6
    "#};
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(workflow, RULE)),
        expected: [("workflow.yml", "unknown-shell-name", "BASH")]
    );
}

/// A default shell of the workflow reaches the steps of a job without a `defaults.run` of its own,
/// and a Linux runner fails a step under `BASH`.
///
/// - `sh` from the workflow in a job with `defaults: {}`: [run 51735184849][from-the-workflow]
/// - `BASH` on a Linux runner: [run 51735185031][uppercase-bash]
///
/// [from-the-workflow]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184849
/// [uppercase-bash]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185031
#[test]
fn a_workflow_default_shell_in_another_case_is_unknown_when_a_step_runs_under_it_on_linux() {
    let reported_with_job = |job: &str| -> Vec<String> {
        let workflow = formatdoc! {r#"
            on: push
            defaults: {{run: {{shell: BASH}}}}
            jobs:
              on-windows:
                runs-on: windows-latest
                steps: [{{run: echo}}]
              test: {job}
        "#};
        texts(&workflow_findings(&workflow, RULE))
            .into_iter()
            .map(|(_, code, text)| format!("{code} at {text}"))
            .collect()
    };
    let unknown = || vec!["unknown-shell-name at BASH".to_owned()];
    similar_asserts::assert_eq!(
        actual: [
            "{runs-on: ubuntu-latest, steps: [{run: echo}]}",
            "{runs-on: ubuntu-latest, defaults: {}, steps: [{run: echo}]}",
            "{runs-on: ubuntu-latest, steps: [{run: echo, shell: sh}, {run: echo}]}",
            "{runs-on: ubuntu-latest, defaults: {run: {shell: bash}}, steps: [{run: echo}]}",
            "{runs-on: ubuntu-latest, defaults: {run: {working-directory: .}}, steps: [{run: echo}]}",
            "{runs-on: ubuntu-latest, steps: [{run: echo, shell: sh}]}",
            "{runs-on: ubuntu-latest, steps: [{uses: actions/checkout@v6}]}",
            "{runs-on: ubuntu-latest, if: false, steps: [{run: echo}]}",
            "{runs-on: ubuntu-latest, steps: [{run: echo, if: false}]}",
            "{runs-on: ubuntu-latest, container: node:22, steps: [{run: echo}]}",
            "{runs-on: macos-latest, steps: [{run: echo}]}",
            "{runs-on: my-runner, steps: [{run: echo}]}",
        ]
        .map(reported_with_job),
        expected: [
            unknown(),
            unknown(),
            unknown(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ]
    );
}

#[test]
fn a_workflow_default_shell_in_another_case_is_renamed_to_a_shell_of_linux() {
    let workflow_with_default = |shell: &str| {
        formatdoc! {r#"
            on: push
            defaults: {{run: {{shell: {shell}}}}}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#}
    };
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow_with_default("BASH"), RULE),
        expected: [applied_fix(
            "Rename \"BASH\" to \"bash\"",
            FixApplicability::Safe,
            &workflow_with_default("bash"),
            &[],
        )]
    );
    let with_windows_powershell = workflow_with_default("PowerShell");
    let wordings: Vec<(String, Option<String>)> = workflow_findings(&with_windows_powershell, RULE)
        .into_iter()
        .map(|finding| (finding.message, finding.help))
        .collect();
    similar_asserts::assert_eq!(
        actual: wordings,
        expected: [(
            "a Linux runner finds no program \"PowerShell\" and fails the step".to_owned(),
            Some("use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path".to_owned()),
        )]
    );
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&with_windows_powershell, RULE),
        expected: []
    );
}

/// GitHub runs a value of a matrix shell like the same text written as the shell, and a Linux
/// runner failed a step under `BASH`.
///
/// - a shell from a matrix: [run 51732678376][from-matrix]
/// - `BASH` on a Linux runner: [run 51735185031][uppercase-bash]
///
/// [from-matrix]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678376
/// [uppercase-bash]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185031
#[test]
fn a_shell_name_in_another_case_from_the_matrix_is_unknown_on_a_linux_runner() {
    let workflow_with = |runner: &str, matrix: &str, shell: &str| {
        formatdoc! {r#"
            on: push
            jobs:
              test:
                strategy: {{matrix: {matrix}}}
                runs-on: {runner}
                defaults:
                  run:
                    shell: {shell}
                steps:
                  - run: echo
        "#}
    };
    let reported =
        |runner: &str, matrix: &str, shell: &str| -> Vec<(String, String, Option<String>)> {
            workflow_findings(&workflow_with(runner, matrix, shell), RULE)
                .into_iter()
                .map(|finding| (finding.text, finding.message, finding.help))
                .collect()
        };
    let without_a_program = |shell: &str, program: &str, help: &str| {
        (
            shell.to_owned(),
            format!(
                "for a matrix combination, a Linux runner finds no program \"{program}\" and fails the step"
            ),
            Some(help.to_owned()),
        )
    };
    let from_matrix = "${{ matrix.shell }}";
    let before_arguments = "${{ matrix.shell }} ${{ matrix.flags }} {0}";
    similar_asserts::assert_eq!(
        actual: [
            reported("ubuntu-latest", "{shell: [BASH]}", from_matrix),
            reported("ubuntu-latest", "{shell: [bash, 'BASH -e {0}', BASH, Cmd]}", from_matrix),
            reported("ubuntu-latest", "{shell: [Bash], flags: ['-e', '-x']}", before_arguments),
        ],
        expected: [
            vec![without_a_program(from_matrix, "BASH", "write bash in the matrix")],
            vec![
                without_a_program(from_matrix, "BASH", "write bash in the matrix"),
                without_a_program(
                    from_matrix,
                    "Cmd",
                    "use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path",
                ),
            ],
            vec![without_a_program(before_arguments, "Bash", "write bash in the matrix")],
        ]
    );
    for (runner, matrix, shell) in [
        ("ubuntu-latest", "{shell: [bash, sh]}", from_matrix),
        (
            "ubuntu-latest",
            "{shell: [bash, BASH], exclude: [{shell: BASH}]}",
            from_matrix,
        ),
        ("windows-latest", "{shell: [BASH]}", from_matrix),
        (
            "${{ matrix.os }}",
            "{os: [ubuntu-latest, windows-latest], shell: [PowerShell]}",
            from_matrix,
        ),
        (
            "ubuntu-latest",
            "{debug: [true]}",
            "${{ inputs.debug && 'BASH' || 'bash' }}",
        ),
        (
            "ubuntu-latest",
            "{flags: ['-e']}",
            "${{ inputs.debug && 'BASH' || 'bash' }} ${{ matrix.flags }} {0}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: reported(runner, matrix, shell),
            expected: Vec::new(),
            "{shell} with {matrix} on {runner}"
        );
    }
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            &workflow_with("ubuntu-latest", "{shell: [BASH]}", from_matrix),
            RULE
        ),
        expected: []
    );
}

/// The Windows branch of such a shell never runs on the Linux runner of the caller.
#[test]
fn a_composite_shell_that_picks_a_windows_name_at_run_time_is_unreported_on_linux() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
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
                  shell: ${{ runner.os == 'Windows' && 'PowerShell' || 'bash' }}
        "#},
        caller,
    );
    similar_asserts::assert_eq!(actual: findings(&fixture.build(), RULE), expected: []);
}

/// A step of an action with `shell: sh` ran and succeeded on the image `windows-2025-vs2026` in
/// [run 51182310311][run].
///
/// [run]: https://github.com/codecov/codecov-action/actions/runs/51182310311/job/158079684208
#[test]
fn sh_is_a_built_in_shell_on_windows() {
    let reported = |shell: &str| {
        workflow_findings(
            &formatdoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: windows-latest
                    steps:
                      - run: echo
                        shell: {shell}
            "#},
            RULE,
        )
        .into_iter()
        .map(|finding| (finding.message, finding.help))
        .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [reported("sh"), reported("dash")],
        expected: [
            Vec::new(),
            vec![(
                "shell \"dash\" is not a built-in shell on Windows".to_owned(),
                Some(
                    "use one of \"bash\", \"cmd\", \"powershell\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path".to_owned()
                ),
            )],
        ]
    );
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
                runs-on: ubuntu-latest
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
                  shell: cmd
        "#},
        caller,
    );
    let findings = findings(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("local/action.yml", "unknown-shell-name", "cmd")]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "shell \"cmd\" is not a built-in shell on macOS or Linux"
    );
}

#[test]
fn platforms_come_from_runner_labels() {
    let runners = ["ubuntu-latest", "windows-latest"];
    let actual: Vec<(&str, OwnedFindingTexts)> = runners
        .iter()
        .map(|runs_on| {
            let findings = workflow_findings(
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
            );
            (*runs_on, owned_texts(&findings))
        })
        .collect();
    let expected: Vec<(&str, OwnedFindingTexts)> = vec![
        (
            "ubuntu-latest",
            vec![(
                "workflow.yml".to_owned(),
                "unknown-shell-name".to_owned(),
                "cmd".to_owned(),
            )],
        ),
        ("windows-latest", Vec::new()),
    ];
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

fn workflow_with_shell(shell: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
                shell: {shell}
    "#}
}

#[test]
fn a_shell_name_option_or_option_value_with_one_close_spelling_is_renamed_to_it() {
    for (written, title, fixed) in [
        ("bassh", "Rename \"bassh\" to \"bash\"", "bash"),
        (
            "bash --nrc {0}",
            "Rename \"--nrc\" to \"--norc\"",
            "bash --norc {0}",
        ),
        (
            "bash -euo -pipefail {0}",
            "Rename \"-pipefail\" to \"pipefail\"",
            "bash -euo pipefail {0}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&workflow_with_shell(written), RULE),
            expected: [applied_fix(
                title,
                FixApplicability::NeedsReview,
                &workflow_with_shell(fixed),
                &[],
            )],
            "{written}"
        );
    }
}

#[test]
fn a_shell_name_between_two_equally_close_shells_gets_no_rename() {
    let input = workflow_with_shell("bsh");
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(&input, RULE)),
        expected: [("workflow.yml", "unknown-shell-name", "bsh")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&input, RULE), expected: []);
}
