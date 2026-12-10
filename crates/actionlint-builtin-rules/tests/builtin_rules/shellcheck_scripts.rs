use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::{RunScriptDiagnostics, ShellCheckScripts, builtin_rule_set};
use actionlint_diagnostic::Severity;
use actionlint_rule_api::RuleSet;
use actionlint_script_analysis::{
    ReportedWhen, ScriptDiagnosisCompleteness, ScriptFinding, ScriptFindingCode,
    ScriptFindingSeverity, ShellScript, TemplatedDiagnosis, TemplatedFinding,
};
use indoc::{formatdoc, indoc};

use crate::common::{
    Finding, OwnedFindingTexts, ProjectFixture, findings, manifest_findings, owned_texts,
    skipped_rule_note_parts, skipped_rule_notes_naming_rule,
    skipped_rule_notes_of_completeness_naming_rule, texts, workflow_findings,
};

const RULE: &str = "shellcheck";

fn job_with_steps(steps: &str) -> String {
    formatdoc!(
        r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
        {steps}"#
    )
}

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &job_with_steps("      - run: echo $1\n"));
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo $1
                  shell: bash
        "#},
    );
    let findings = findings(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "SC2086", "$1"),
            ("action.yml", "SC2086", "$1"),
        ]
    );
    let expected = "Double quote to prevent globbing and word splitting";
    similar_asserts::assert_eq!(actual: findings[0].message, expected: expected);
    similar_asserts::assert_eq!(actual: findings[1].message, expected: expected);
}

#[test]
fn findings_in_a_literal_block_map_to_their_source_line() {
    let findings = workflow_findings(
        &job_with_steps(concat!(
            "      - run: |\n",
            "          echo ok\n",
            "          echo $1\n",
        )),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "SC2086", "$1")]
    );
}

#[test]
fn findings_in_a_folded_block_map_across_folded_line_breaks() {
    let findings = workflow_findings(
        &job_with_steps(concat!(
            "      - run: >\n",
            "          echo\n",
            "          ok $1\n",
        )),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "SC2086", "$1")]
    );
}

#[test]
fn findings_in_a_double_quoted_scalar_map_across_escape_sequences() {
    let findings = workflow_findings(
        &job_with_steps("      - run: \"true\\n\\techo \\u00e9 $1\"\n"),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "SC2086", "$1")]
    );
}

#[test]
fn an_aliased_script_is_checked_where_its_anchor_holds_the_text() {
    let findings = workflow_findings(
        &job_with_steps(concat!(
            "      - run: &script echo $1\n",
            "      - run: *script\n",
            "      - run: [echo, $1]\n",
        )),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "SC2086", "$1")]
    );
}

fn step_findings(step: &str) -> Vec<Finding> {
    let indented: String = step.lines().map(|line| format!("      {line}\n")).collect();
    workflow_findings(&job_with_steps(&indented), RULE)
}

#[test]
fn findings_in_scripts_holding_templates_map_to_the_source_in_every_scalar_style() {
    let cases = [
        (
            "literal block",
            indoc! {r#"
                - run: |
                    echo ${{ github.sha }}
                    ok $1
            "#},
        ),
        (
            "folded block",
            indoc! {r#"
                - run: >
                    echo ${{ github.sha }}
                    ok $1
            "#},
        ),
        (
            "double-quoted scalar",
            indoc! {r#"
                - run: "echo \"${{ github.ref }}\"\t$1"
            "#},
        ),
        (
            "single-quoted scalar",
            indoc! {r#"
                - run: 'echo ''${{ github.ref }}'' $1'
            "#},
        ),
        (
            "folded block with a known template value",
            indoc! {r#"
                - run: >
                    echo
                    ${{ github.event_name == 'push' && '$HOME' || 'x' }}
            "#},
        ),
        (
            "double-quoted scalar with a known template value",
            indoc! {r#"
                - run: "echo ${{ github.event_name == 'push' && '$HOME' || 'x' }}"
            "#},
        ),
    ];
    let actual: Vec<(&str, Vec<(String, String)>)> = cases
        .iter()
        .map(|(case, step)| {
            let codes_and_texts = step_findings(step)
                .into_iter()
                .map(|finding| (finding.message, finding.text))
                .collect();
            (*case, codes_and_texts)
        })
        .collect();
    let quote = || "Double quote to prevent globbing and word splitting".to_owned();
    let quote_when_push = || {
        "Double quote to prevent globbing and word splitting \
         (when ${{ github.event_name == 'push' && '$HOME' || 'x' }} is \"$HOME\")"
            .to_owned()
    };
    let known_template = || "${{ github.event_name == 'push' && '$HOME' || 'x' }}".to_owned();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("literal block", vec![(quote(), "$1".to_owned())]),
            ("folded block", vec![(quote(), "$1".to_owned())]),
            (
                "double-quoted scalar",
                vec![
                    (
                        "Quote repeated spaces to avoid them collapsing into one".to_owned(),
                        r#"echo \"${{ github.ref }}\"\t$1"#.to_owned(),
                    ),
                    (quote(), "$1".to_owned()),
                ],
            ),
            ("single-quoted scalar", vec![(quote(), "$1".to_owned())]),
            (
                "folded block with a known template value",
                vec![(quote_when_push(), known_template())],
            ),
            (
                "double-quoted scalar with a known template value",
                vec![(quote_when_push(), known_template())],
            ),
        ]
    );
}

#[test]
fn each_finding_has_the_shellcheck_code_and_the_severity_that_shellcheck_gives_it() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        &job_with_steps(concat!(
            "      - run: '[ -z \"$x\"]'\n",
            "      - run: cd dir\n",
            "        shell: bash {0}\n",
            "      - run: echo $1\n",
            "      - run: x=`date`\n",
        )),
    );
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    let codes_texts_and_severities: Vec<(&str, &str, Severity)> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == RULE)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            (
                diagnostic.code().as_str(),
                source.slice(diagnostic.origin().span).unwrap(),
                diagnostic.severity(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: codes_texts_and_severities,
        expected: [
            ("SC1073", "", Severity::Error),
            ("SC1019", "", Severity::Error),
            ("SC1020", "", Severity::Error),
            ("SC1072", "", Severity::Error),
            ("SC2164", "cd dir", Severity::Warning),
            ("SC2086", "$1", Severity::Information),
            ("SC2034", "x", Severity::Warning),
            ("SC2006", "`date`", Severity::Information),
        ]
    );
    let cd_message = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "SC2164")
        .map(|diagnostic| diagnostic.message());
    similar_asserts::assert_eq!(
        actual: cd_message,
        expected: Some("Use 'cd ... || exit' or 'cd ... || return' in case cd fails")
    );
}

#[test]
fn the_effective_shell_chooses_the_dialect_or_skips_the_script() {
    let steps = [
        concat!("      - run: '[[ -n $x ]]'\n", "        shell: sh\n",),
        concat!(
            "      - run: '[[ -n $x ]]'\n",
            "        shell: bash -e {0}\n",
        ),
        concat!("      - run: echo $1\n", "        shell: bash -e\n",),
        concat!("      - run: echo $1\n", "        shell: pwsh\n",),
        concat!(
            "      - run: echo $1\n",
            "        shell: ${{ inputs.shell }}\n",
        ),
        concat!("      - run: echo $1\n", "        shell: SH\n",),
    ]
    .concat();
    let findings = workflow_findings(&job_with_steps(&steps), RULE);
    let codes: Vec<&str> = findings
        .iter()
        .map(|finding| finding.code.as_str())
        .collect();
    similar_asserts::assert_eq!(actual: codes, expected: ["SC3010", "SC2086"]);
}

#[test]
fn runner_defaults_check_linux_and_macos_and_skip_windows_and_unknown_runners() {
    let runners = [
        "ubuntu-latest",
        "macos-latest",
        "windows-latest",
        "${{ matrix.os }}",
    ];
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
                              - run: echo $1
                    "#
                ),
                RULE,
            );
            (*runs_on, owned_texts(&findings))
        })
        .collect();
    let positional_parameter = || {
        vec![(
            "workflow.yml".to_owned(),
            "SC2086".to_owned(),
            "$1".to_owned(),
        )]
    };
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("ubuntu-latest", positional_parameter()),
            ("macos-latest", positional_parameter()),
            ("windows-latest", Vec::new()),
            ("${{ matrix.os }}", Vec::new()),
        ]
    );
    let defaults = workflow_findings(
        indoc! {r#"
            on: push
            defaults:
              run:
                shell: ${{ inputs.shell }}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo $1
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(actual: defaults, expected: []);
}

#[test]
fn a_job_default_shell_chooses_the_dialect_of_its_scripts() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: sh
                steps:
                  - run: "[[ -n x ]]"
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.text.as_str(), finding.message.as_str()))
            .collect::<Vec<_>>(),
        expected: vec![(
            "SC3010",
            "[[ -n x ]]",
            "In POSIX sh, [[ ]] is undefined",
        )]
    );
}

#[test]
fn skipped_scripts_are_noted_once_per_file_and_shell() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              unix:
                runs-on: ubuntu-latest
                steps:
                  - run: echo $1
                    shell: pwsh
                  - run: echo $2
                    shell: pwsh
                  - run: echo $1
                    shell: perl {0}
                  - run: echo $1
                    shell: bash -c {0}
                  - run: echo $1
                    shell: bash ${{ inputs.flags }} {0}
                  - run: echo $1
                    shell: sh -o pipefail {0}
                  - run: echo $1
                    shell: ${{ inputs.shell }}
                  - run: echo $1
                    shell: bash -euo -pipefail {0}
              windows:
                runs-on: windows-latest
                steps:
                  - run: echo $1
                  - run: echo $1
                    shell: bash -o 'pipefail' {0}
              unknown:
                runs-on: ${{ inputs.runner }}
                steps:
                  - run: echo $1
              computed-defaults:
                runs-on: ubuntu-latest
                defaults:
                  run: ${{ fromJSON(inputs.defaults) }}
                steps:
                  - run: echo $1
              computed-container:
                runs-on: ubuntu-latest
                container: ${{ inputs.image }}
                steps:
                  - run: echo $1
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
                - run: echo $1
                  shell: python
                - run: echo $1
        "#},
    );
    let note = |explanation: &str, document: &str, location_texts: &[&str]| {
        skipped_rule_note_parts(explanation, document, location_texts)
    };
    similar_asserts::assert_eq!(
        actual: skipped_rule_notes_naming_rule(&fixture.build(), RULE),
        expected: vec![
            note(
                "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: pwsh"#},
                    indoc! {r#"
                    run: echo $2
                            shell: pwsh"#}],
            ),
            note(
                "cannot check the run scripts under shell \"perl {0}\", a shell other than bash and sh",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: perl {0}"#}],
            ),
            note(
                "cannot check the run scripts under shell \"bash -c {0}\", where the shell reads no script file from {0}",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: bash -c {0}"#}],
            ),
            note(
                "cannot check the run scripts whose shell holds an expression",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: bash ${{ inputs.flags }} {0}"#},
                    indoc! {r#"
                    run: echo $1
                            shell: ${{ inputs.shell }}"#}],
            ),
            note(
                "cannot check the run scripts under shell \"sh -o pipefail {0}\", whose options lie outside the known options of that shell",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: sh -o pipefail {0}"#}],
            ),
            note(
                "cannot check the run scripts without a shell on Windows runners, which run them in PowerShell",
                "workflow.yml",
                &["run: echo $1"],
            ),
            note(
                "cannot check the run scripts under shell \"bash -o 'pipefail' {0}\" outside Linux and macOS runners, where the program decides the meaning of single quotes",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: bash -o 'pipefail' {0}"#}],
            ),
            note(
                "cannot check the run scripts without a shell on runners of unknown platform",
                "workflow.yml",
                &["run: echo $1"],
            ),
            note(
                "cannot check the run scripts under run defaults written as an expression",
                "workflow.yml",
                &["run: echo $1"],
            ),
            note(
                "cannot check the run scripts without a shell in a job whose container image is an expression or missing",
                "workflow.yml",
                &["run: echo $1"],
            ),
            note(
                "cannot check the run scripts under shell \"python\", a shell other than bash and sh",
                "action.yml",
                &[indoc! {r#"
                    run: echo $1
                          shell: python"#}],
            ),
        ]
    );
}

/// The excluded codes follow the ShellCheck preparation of the Go implementation.
///
/// - [`preparation.jq`, line 25][excluded-codes]
///
/// [excluded-codes]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/bundledproviders/shellcheck/preparation.jq#L25
#[test]
fn excluded_codes_follow_the_go_implementation() {
    let findings = manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: |
                    source ./env.sh
                    echo "$UNDEFINED_ELSEWHERE"
                    if [ "a" = "b" ]; then echo; fi
                    for x in 1; do echo "$x"; done
                  shell: bash
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(actual: findings, expected: []);
}

#[test]
fn a_failing_cd_ends_the_script_under_the_runner_default_arguments() {
    let findings = workflow_findings(
        include_str!("testdata/shellcheck/errexit_by_shell.yaml"),
        RULE,
    );
    let reported: Vec<&str> = findings
        .iter()
        .filter(|finding| finding.code == "SC2164")
        .map(|finding| finding.text.as_str())
        .collect();
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [
            "cd custom_bash_without_errexit",
            "cd custom_bash_with_pipefail_only",
            "cd custom_sh_without_errexit",
        ]
    );
}

#[test]
fn a_failing_cd_in_a_composite_action_ends_the_script_under_the_selected_shell() {
    let findings = manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: cd bash_step
                  shell: bash
                - run: cd sh_step
                  shell: sh
                - run: cd bare_step
                  shell: bash {0}
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("action.yml", "SC2164", "cd bare_step")]
    );
}

#[test]
fn shell_arguments_the_runner_cannot_pass_a_script_to_are_skipped() {
    let shells = [
        "bash -c {0}",
        "bash --bogus {0}",
        "sh --posix {0}",
        "bash -o ${{ inputs.option }} {0}",
        "bash -u {0}",
    ];
    let actual: Vec<(&str, OwnedFindingTexts)> = shells
        .iter()
        .map(|shell| {
            let step = formatdoc! {r#"
                - run: echo $1
                  shell: {shell}
            "#};
            (*shell, owned_texts(&step_findings(&step)))
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("bash -c {0}", Vec::new()),
            ("bash --bogus {0}", Vec::new()),
            ("sh --posix {0}", Vec::new()),
            ("bash -o ${{ inputs.option }} {0}", Vec::new()),
            (
                "bash -u {0}",
                vec![(
                    "workflow.yml".to_owned(),
                    "SC2086".to_owned(),
                    "$1".to_owned(),
                )],
            ),
        ]
    );
}

#[test]
fn single_quotes_after_the_script_path_are_trusted_only_on_unix_runners() {
    let runners = [
        "ubuntu-latest",
        "macos-latest",
        "windows-latest",
        "${{ matrix.os }}",
    ];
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
                              - run: echo $1
                                shell: bash -e {{0}} 'x y'
                    "#
                ),
                RULE,
            );
            (*runs_on, owned_texts(&findings))
        })
        .collect();
    let positional_parameter = || {
        vec![(
            "workflow.yml".to_owned(),
            "SC2086".to_owned(),
            "$1".to_owned(),
        )]
    };
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("ubuntu-latest", positional_parameter()),
            ("macos-latest", positional_parameter()),
            ("windows-latest", Vec::new()),
            ("${{ matrix.os }}", Vec::new()),
        ]
    );
}

#[test]
fn environment_names_are_exported_so_that_an_assignment_to_them_is_not_unused() {
    let job = |runs_on: &str, shell: &str| {
        formatdoc!(
            r#"
                on: push
                env:
                  workflow_name: w
                jobs:
                  test:
                    runs-on: {runs_on}
                    env:
                      JOB_NAME: j
                    steps:
                      - run: |
                          workflow_name=1
                          JOB_NAME=2
                          STEP_NAME=3
                          GITHUB_SHA=4
                          RUNNER_OS=5
                          undeclared=6
                {shell}        env:
                          STEP_NAME: s
            "#
        )
    };
    let unused = |text: &str| -> Vec<String> {
        workflow_findings(text, RULE)
            .into_iter()
            .filter(|finding| finding.code == "SC2034")
            .map(|finding| finding.text)
            .collect()
    };
    similar_asserts::assert_eq!(actual: unused(&job("ubuntu-latest", "")), expected: ["undeclared"]);
    similar_asserts::assert_eq!(actual: unused(&job("macos-latest", "")), expected: ["undeclared"]);
    let on_windows = unused(&job("windows-latest", "        shell: bash\n"));
    similar_asserts::assert_eq!(
        actual: on_windows,
        expected: [
            "workflow_name",
            "JOB_NAME",
            "STEP_NAME",
            "GITHUB_SHA",
            "RUNNER_OS",
            "undeclared"
        ]
    );
    similar_asserts::assert_eq!(
        actual: unused(&job("${{ matrix.os }}", "        shell: bash\n")),
        expected: on_windows
    );
}

fn unused_assignments(findings: &[Finding]) -> Vec<&str> {
    findings
        .iter()
        .filter(|finding| finding.code == "SC2034")
        .map(|finding| finding.text.as_str())
        .collect()
}

#[test]
fn composite_steps_export_the_caller_environment_and_their_runtime_names_on_unix_runners() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                env:
                  CALLER_NAME: c
                steps:
                  - uses: ./local
                  - run: GITHUB_ACTION_PATH=1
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
                - run: |
                    GITHUB_ACTION_PATH=1
                    CALLER_NAME=2
                    STEP_ONLY=3
                    other=4
                  shell: bash
                  env:
                    STEP_ONLY: x
        "#},
        caller,
    );
    let findings = findings(&fixture.build(), RULE);
    let unused_per_document: Vec<(&str, Vec<String>)> = ["local/action.yml", "workflow.yml"]
        .into_iter()
        .map(|document| {
            let of_document: Vec<Finding> = findings
                .iter()
                .filter(|finding| finding.document == document)
                .cloned()
                .collect();
            (
                document,
                unused_assignments(&of_document)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: unused_per_document,
        expected: vec![
            ("local/action.yml", vec!["other".to_owned()]),
            ("workflow.yml", vec!["GITHUB_ACTION_PATH".to_owned()]),
        ]
    );
}

#[test]
fn a_composite_action_without_a_known_caller_exports_no_names() {
    let findings = manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: |
                    GITHUB_ACTION_PATH=1
                    CALLER_NAME=2
                    STEP_ONLY=3
                    other=4
                  shell: bash
                  env:
                    STEP_ONLY: x
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: unused_assignments(&findings),
        expected: ["GITHUB_ACTION_PATH", "CALLER_NAME", "STEP_ONLY", "other"]
    );
}

#[test]
fn variables_missing_from_a_fully_literal_environment_stay_unreported() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            env:
              A: a
            jobs:
              test:
                runs-on: ubuntu-latest
                env:
                  B: b
                steps:
                  - run: echo "$A $B $C $c"
                    env:
                      D: d
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(actual: findings, expected: []);
}

#[test]
fn computed_and_inserted_environment_names_export_nothing_extra() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                env: ${{ fromJSON(inputs.env) }}
                steps:
                  - run: |
                      known=1
                    env:
                      ${{ inputs.name }}: x
                      ${{ insert }}:
                        NAMED: y
        "#},
        RULE,
    );
    let unused: Vec<&str> = findings
        .iter()
        .filter(|finding| finding.code == "SC2034")
        .map(|finding| finding.text.as_str())
        .collect();
    similar_asserts::assert_eq!(actual: unused, expected: ["known"]);
}

fn codes_texts_and_messages(findings: &[Finding]) -> Vec<(&str, &str, &str)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
            )
        })
        .collect()
}

#[test]
fn known_template_values_are_checked_and_the_findings_name_the_value() {
    let findings = workflow_findings(
        include_str!("testdata/shellcheck/known_template_value.yaml"),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: codes_texts_and_messages(&findings),
        expected: vec![
            (
                "SC2086",
                "${{ github.event_name == 'push' && '$HOME' || 'x' }}",
                "Double quote to prevent globbing and word splitting (when ${{ github.event_name == 'push' && '$HOME' || 'x' }} is \"$HOME\")",
            ),
            (
                "SC1010",
                "",
                "Use semicolon or linefeed before 'done' (or quote to make it literal)",
            ),
        ]
    );
}

#[test]
fn findings_in_several_templates_name_only_the_templates_on_their_rows() {
    let findings = workflow_findings(
        &job_with_steps(concat!(
            "      - run: |\n",
            "          cat ${{ inputs.glob && '*.txt' || '' }} x\n",
            "          echo ${{ github.event_name == 'push' && '$HOME' || 'x' }} $1\n",
        )),
        RULE,
    );
    let codes_and_messages: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.message.as_str()))
        .collect();
    similar_asserts::assert_eq!(
        actual: codes_and_messages,
        expected: [
            (
                "SC2035",
                "Use ./*glob* or -- *glob* so names with dashes won't become options (when ${{ inputs.glob && '*.txt' || '' }} is \"*.txt\")",
            ),
            (
                "SC2086",
                "Double quote to prevent globbing and word splitting (when ${{ github.event_name == 'push' && '$HOME' || 'x' }} is \"$HOME\")",
            ),
            ("SC2086", "Double quote to prevent globbing and word splitting"),
        ]
    );
}

#[test]
fn alternatives_with_unusual_characters_are_quoted_by_code_point() {
    let findings = workflow_findings(
        &job_with_steps(&format!(
            "      - run: echo ${{{{ inputs.a && '$A{}\"x\\y' || 'y' }}}}\n",
            '\u{200B}'
        )),
        RULE,
    );
    let messages: Vec<&str> = findings
        .iter()
        .filter(|finding| finding.code == "SC1073")
        .map(|finding| finding.message.as_str())
        .collect();
    similar_asserts::assert_eq!(
        actual: messages,
        expected: vec![
            "Couldn't parse this double quoted string. Fix to allow more checks \
             (when ${{ inputs.a && '$AU+200B\"x\\y' || 'y' }} is \"$AU+200B\\\"x\\\\y\")",
        ]
    );
}

fn jobs_of_workflow_each_alone(workflow: &str) -> Vec<(String, String)> {
    let (head, jobs) = workflow.split_once("jobs:\n").unwrap();
    let mut each_alone: Vec<(String, String)> = Vec::new();
    for line in jobs.lines() {
        let job_name = line
            .strip_prefix("  ")
            .filter(|rest| !rest.starts_with(' ') && !rest.starts_with('#'))
            .and_then(|rest| rest.strip_suffix(':'));
        match (job_name, each_alone.last_mut()) {
            (Some(name), _) => {
                let mut text = format!("{head}jobs:\n");
                text.push_str(line);
                text.push('\n');
                each_alone.push((name.to_owned(), text));
            }
            (None, Some((_, text))) if line.starts_with(' ') || line.is_empty() => {
                text.push_str(line);
                text.push('\n');
            }
            (None, _) => {}
        }
    }
    each_alone
}

#[test]
fn default_shell_detection_matches_the_go_fixture() {
    let actual: Vec<(String, OwnedFindingTexts)> = jobs_of_workflow_each_alone(include_str!(
        "testdata/shellcheck/default_shell_detection.yaml"
    ))
    .into_iter()
    .map(|(job, workflow)| (job, owned_texts(&workflow_findings(&workflow, RULE))))
    .collect();
    let checked = || {
        vec![
            (
                "workflow.yml".to_owned(),
                "SC2086".to_owned(),
                "$Env".to_owned(),
            ),
            (
                "workflow.yml".to_owned(),
                "SC2283".to_owned(),
                "=".to_owned(),
            ),
        ]
    };
    similar_asserts::assert_eq!(
        actual: actual,
        expected: [
            "job-level",
            "step-level",
            "step-level-2",
            "step-level-1",
            "custom-bash",
            "custom-sh",
        ]
        .into_iter()
        .map(|job| (job.to_owned(), checked()))
        .collect::<Vec<_>>()
    );
}

#[test]
fn scripts_of_other_shells_are_not_checked_in_the_go_fixtures() {
    let fixtures = [
        (
            "job_default_shell_pwsh.yaml",
            include_str!("testdata/shellcheck/job_default_shell_pwsh.yaml"),
        ),
        (
            "workflow_default_shell_pwsh.yaml",
            include_str!("testdata/shellcheck/workflow_default_shell_pwsh.yaml"),
        ),
        (
            "windows_runner_default_shell.yaml",
            include_str!("testdata/shellcheck/windows_runner_default_shell.yaml"),
        ),
    ];
    let actual: Vec<(&str, Vec<Finding>)> = fixtures
        .iter()
        .map(|(name, text)| (*name, workflow_findings(text, RULE)))
        .collect();
    let expected: Vec<(&str, Vec<Finding>)> = fixtures
        .iter()
        .map(|(name, _)| (*name, Vec::new()))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn positions_match_the_go_integration_fixture() {
    let findings = workflow_findings(
        include_str!("testdata/shellcheck/shellcheck_integration.yaml"),
        RULE,
    );
    let quote = "Double quote to prevent globbing and word splitting";
    similar_asserts::assert_eq!(
        actual: codes_texts_and_messages(&findings),
        expected: vec![
            ("SC2086", "$FOO", quote),
            ("SC2086", "$FOO", quote),
            ("SC2086", "$FOO", quote),
            ("SC2086", "$FOO", quote),
            ("SC2086", "$FOO", quote),
            (
                "SC2291",
                "echo \"x\"\t$FOO",
                "Quote repeated spaces to avoid them collapsing into one",
            ),
            ("SC2086", "$FOO", quote),
        ]
    );
}

#[test]
fn a_job_container_runs_a_script_without_a_shell_through_sh() {
    let containers = [
        ("container: node:22", "    container: node:22\n"),
        ("no container", ""),
        ("container: ''", "    container: ''\n"),
        (
            "container: ${{ inputs.image }}",
            "    container: ${{ inputs.image }}\n",
        ),
    ];
    let actual: Vec<(&str, Vec<String>)> = containers
        .iter()
        .map(|(case, container)| {
            let messages = workflow_findings(
                &formatdoc!(
                    r#"
                        on: push
                        jobs:
                          test:
                            runs-on: ubuntu-latest
                        {container}    steps:
                              - run: "[[ -n x ]] && echo x"
                    "#
                ),
                RULE,
            )
            .into_iter()
            .filter(|finding| finding.code == "SC3010")
            .map(|finding| finding.message)
            .collect();
            (*case, messages)
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            (
                "container: node:22",
                vec!["In POSIX sh, [[ ]] is undefined".to_owned()],
            ),
            ("no container", Vec::new()),
            ("container: ''", Vec::new()),
            ("container: ${{ inputs.image }}", Vec::new()),
        ]
    );
}

struct StoppedDataflowWithAFindingOutsideTheScript;

impl RunScriptDiagnostics for StoppedDataflowWithAFindingOutsideTheScript {
    fn diagnose_run_script(&self, script: &ShellScript<'_>) -> TemplatedDiagnosis {
        let outside = script.text.len() + 10;
        TemplatedDiagnosis {
            findings: vec![TemplatedFinding {
                finding: ScriptFinding {
                    byte_range: outside..outside + 5,
                    severity: ScriptFindingSeverity::Warning,
                    code: ScriptFindingCode::ShellCheck(2154),
                    description: "Placed outside the script.".to_owned(),
                },
                reported_when: ReportedWhen::Always,
            }],
            completeness: ScriptDiagnosisCompleteness::DataflowChecksStopped {
                internal_error: "Missing root",
            },
        }
    }
}

#[test]
fn a_stopped_dataflow_analysis_is_noted_and_an_unplaced_finding_lands_on_the_script() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &job_with_steps("      - run: echo $1\n"));
    let project = fixture.build();
    let rules = RuleSet::new()
        .with_rule(ShellCheckScripts::with_backend(
            StoppedDataflowWithAFindingOutsideTheScript,
        ))
        .unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: Vec::new());
    let placed: Vec<(&str, &str)> = report
        .diagnostics
        .iter()
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            (
                source.slice(diagnostic.origin().span).unwrap(),
                diagnostic.message(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: placed,
        expected: vec![("echo $1", "Placed outside the script")]
    );
    similar_asserts::assert_eq!(
        actual: skipped_rule_notes_of_completeness_naming_rule(&project, &report.completeness, RULE),
        expected: vec![skipped_rule_note_parts(
            "cannot report dataflow findings for a run script, where ShellCheck stopped its dataflow analysis with \"Missing root\"",
            "workflow.yml",
            &["run: echo $1"],
        )]
    );
}
