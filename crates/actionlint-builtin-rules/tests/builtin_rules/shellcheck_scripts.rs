use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::{RunScriptDiagnostics, ShellCheckScripts, builtin_rule_set};
use actionlint_diagnostic::IncompletenessNote;
use actionlint_rule_api::RuleSet;
use actionlint_script_analysis::{
    ReportedWhen, ScriptDiagnosisCompleteness, ScriptFinding, ScriptFindingCode,
    ScriptFindingSeverity, ShellScript, TemplatedDiagnosis, TemplatedFinding,
};
use actionlint_source_text::ColumnUnit;
use indoc::{formatdoc, indoc};

use crate::common::{ProjectFixture, findings, manifest_findings, texts, workflow_findings};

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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "shellcheck-information", "$1"),
            ("action.yml", "shellcheck-information", "$1"),
        ]
    );
    let expected = "SC2086: Double quote to prevent globbing and word splitting";
    assert_eq!(findings[0].message, expected);
    assert_eq!(findings[1].message, expected);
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
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "shellcheck-information", "$1")]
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
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "shellcheck-information", "$1")]
    );
}

#[test]
fn findings_in_a_double_quoted_scalar_map_across_escape_sequences() {
    let findings = workflow_findings(
        &job_with_steps("      - run: \"true\\n\\techo \\u00e9 $1\"\n"),
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "shellcheck-information", "$1")]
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
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "shellcheck-information", "$1")]
    );
}

#[test]
fn template_expressions_are_masked_and_keep_later_offsets() {
    let findings = workflow_findings(
        &job_with_steps(concat!(
            "      - run: |\n",
            "          if ${{ contains(github.ref, 'é}}') }}; then echo $1; fi\n",
            "          echo \"${{ github.ref }}\" $2\n",
        )),
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "shellcheck-information", "$1"),
            ("workflow.yml", "shellcheck-information", "$2"),
        ]
    );
}

#[test]
fn severities_choose_the_rule_code() {
    let findings = workflow_findings(
        &job_with_steps(concat!(
            "      - run: '[ -z \"$x\"]'\n",
            "      - run: cd dir\n",
            "        shell: bash {0}\n",
            "      - run: echo $1\n",
            "      - run: x=`date`\n",
        )),
        RULE,
    );
    let codes: Vec<(&str, &str, &str)> = findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.get(..6).unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        codes,
        [
            ("shellcheck-error", "", "SC1073"),
            ("shellcheck-error", "", "SC1019"),
            ("shellcheck-error", "", "SC1020"),
            ("shellcheck-error", "", "SC1072"),
            ("shellcheck-warning", "cd dir", "SC2164"),
            ("shellcheck-information", "$1", "SC2086"),
            ("shellcheck-warning", "x", "SC2034"),
            ("shellcheck-style", "`date`", "SC2006"),
        ]
    );
    assert_eq!(
        findings[4].message,
        "SC2164: Use 'cd ... || exit' or 'cd ... || return' in case cd fails"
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
    let codes: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.message.get(..6).unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        codes,
        [
            ("shellcheck-warning", "SC3010"),
            ("shellcheck-information", "SC2086"),
        ]
    );
}

#[test]
fn runner_defaults_check_linux_and_macos_and_skip_windows_and_unknown_runners() {
    let on = |runs_on: &str| {
        workflow_findings(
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
        )
        .len()
    };
    assert_eq!(on("ubuntu-latest"), 1);
    assert_eq!(on("macos-latest"), 1);
    assert_eq!(on("windows-latest"), 0);
    assert_eq!(on("${{ matrix.os }}"), 0);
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
    assert_eq!(defaults, []);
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
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    assert_eq!(
        report
            .completeness
            .notes()
            .into_iter()
            .filter_map(|note| match note {
                IncompletenessNote::RulesSkipped { rules, reason, .. }
                    if rules.iter().any(|rule| rule.as_str() == "shellcheck") =>
                {
                    Some(reason)
                }
                IncompletenessNote::Reason { .. } | IncompletenessNote::RulesSkipped { .. } => None,
            })
            .collect::<Vec<_>>(),
        [
            "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh in workflow.yml",
            "cannot check the run scripts under shell \"perl {0}\", a shell other than bash and sh in workflow.yml",
            "cannot check the run scripts under shell \"bash -c {0}\", where the shell reads no script file from {0} in workflow.yml",
            "cannot check the run scripts whose shell holds an expression in workflow.yml",
            "cannot check the run scripts under shell \"sh -o pipefail {0}\", whose options lie outside the known options of that shell in workflow.yml",
            "cannot check the run scripts without a shell on Windows runners, which run them in PowerShell in workflow.yml",
            "cannot check the run scripts under shell \"bash -o 'pipefail' {0}\" outside Linux and macOS runners, where the program decides the meaning of single quotes in workflow.yml",
            "cannot check the run scripts without a shell on runners of unknown platform in workflow.yml",
            "cannot check the run scripts under run defaults written as an expression in workflow.yml",
            "cannot check the run scripts without a shell in a job whose container image is an expression or missing in workflow.yml",
            "cannot check the run scripts under shell \"python\", a shell other than bash and sh in action.yml",
        ]
    );
}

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
    assert_eq!(findings, []);
}

fn positioned_messages(text: &str) -> Vec<(u32, u32, String)> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", text);
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    assert_eq!(report.rule_defects, []);
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == RULE)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            let position = source
                .line_column(
                    diagnostic.origin().span.start(),
                    ColumnUnit::UnicodeScalarValues,
                )
                .unwrap();
            (
                position.one_based_line,
                position.one_based_column,
                diagnostic.message().to_owned(),
            )
        })
        .collect()
}

fn lines_and_columns(text: &str) -> Vec<(u32, u32)> {
    positioned_messages(text)
        .into_iter()
        .map(|(line, column, _)| (line, column))
        .collect()
}

#[test]
fn a_failing_cd_ends_the_script_under_the_runner_default_arguments() {
    let findings = workflow_findings(
        include_str!("testdata/shellcheck/errexit_by_shell.yaml"),
        RULE,
    );
    let reported: Vec<&str> = findings
        .iter()
        .filter(|finding| finding.message.starts_with("SC2164"))
        .map(|finding| finding.text.as_str())
        .collect();
    assert_eq!(
        reported,
        [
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
    assert_eq!(
        texts(&findings),
        [("action.yml", "shellcheck-warning", "cd bare_step")]
    );
}

#[test]
fn shell_arguments_the_runner_cannot_pass_a_script_to_are_skipped() {
    let steps = [
        concat!(
            "      - run: echo $1\n",
            "        shell: bash -x --norc {0}\n",
        ),
        concat!("      - run: echo $1\n", "        shell: bash -c {0}\n",),
        concat!(
            "      - run: echo $1\n",
            "        shell: bash --bogus {0}\n",
        ),
        concat!("      - run: echo $1\n", "        shell: sh --posix {0}\n",),
        concat!(
            "      - run: echo $1\n",
            "        shell: bash -o ${{ inputs.option }} {0}\n",
        ),
        concat!("      - run: echo $1\n", "        shell: bash -u {0}\n",),
    ]
    .concat();
    let findings = workflow_findings(&job_with_steps(&steps), RULE);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code, "shellcheck-information");
}

#[test]
fn single_quotes_after_the_script_path_are_trusted_only_on_unix_runners() {
    let on = |runs_on: &str| {
        workflow_findings(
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
        )
        .len()
    };
    assert_eq!(on("ubuntu-latest"), 1);
    assert_eq!(on("macos-latest"), 1);
    assert_eq!(on("windows-latest"), 0);
    assert_eq!(on("${{ matrix.os }}"), 0);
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
            .filter(|finding| finding.message.starts_with("SC2034"))
            .map(|finding| finding.text)
            .collect()
    };
    assert_eq!(unused(&job("ubuntu-latest", "")), ["undeclared"]);
    assert_eq!(unused(&job("macos-latest", "")), ["undeclared"]);
    let on_windows = unused(&job("windows-latest", "        shell: bash\n"));
    assert_eq!(
        on_windows,
        [
            "workflow_name",
            "JOB_NAME",
            "STEP_NAME",
            "GITHUB_SHA",
            "RUNNER_OS",
            "undeclared"
        ]
    );
    assert_eq!(
        unused(&job("${{ matrix.os }}", "        shell: bash\n")),
        on_windows
    );
}

fn unused_assignments(findings: &[crate::common::Finding]) -> Vec<&str> {
    findings
        .iter()
        .filter(|finding| finding.message.starts_with("SC2034"))
        .map(|finding| finding.text.as_str())
        .collect()
}

const COMPOSITE_ASSIGNING_NAMES: &str = indoc! {r#"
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
"#};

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
    fixture.manifest_called_by("local/action.yml", COMPOSITE_ASSIGNING_NAMES, caller);
    let findings = findings(&fixture.build(), RULE);
    let composite: Vec<_> = findings
        .iter()
        .filter(|finding| finding.document == "local/action.yml")
        .cloned()
        .collect();
    assert_eq!(unused_assignments(&composite), ["other"]);
    let workflow: Vec<_> = findings
        .iter()
        .filter(|finding| finding.document == "workflow.yml")
        .cloned()
        .collect();
    assert_eq!(unused_assignments(&workflow), ["GITHUB_ACTION_PATH"]);
}

#[test]
fn a_composite_action_without_a_known_caller_exports_no_names() {
    let findings = manifest_findings(COMPOSITE_ASSIGNING_NAMES, RULE);
    assert_eq!(
        unused_assignments(&findings),
        ["GITHUB_ACTION_PATH", "CALLER_NAME", "STEP_ONLY", "other"]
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
    assert_eq!(findings, []);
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
        .filter(|finding| finding.message.starts_with("SC2034"))
        .map(|finding| finding.text.as_str())
        .collect();
    assert_eq!(unused, ["known"]);
}

#[test]
fn known_template_values_are_checked_and_the_findings_name_the_value() {
    let template = "${{ github.event_name == 'push' && '$HOME' || 'x' }}";
    let text = include_str!("testdata/shellcheck/known_template_value.yaml");
    let messages = positioned_messages(text);
    let expected_column = u32::try_from("      - run: echo ".chars().count() + 1).unwrap();
    assert_eq!(
        messages[0],
        (
            6,
            expected_column,
            format!(
                "SC2086: Double quote to prevent globbing and word splitting (when {template} is \"$HOME\")"
            )
        )
    );
    assert_eq!(messages.len(), 2);
    assert_eq!(
        messages[1].2,
        "SC1010: Use semicolon or linefeed before 'done' (or quote to make it literal)"
    );
    assert_eq!(
        messages[1].1,
        expected_column + u32::try_from(template.chars().count()).unwrap() + 1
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
    let messages: Vec<&str> = findings
        .iter()
        .map(|finding| finding.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "SC2035: Use ./*glob* or -- *glob* so names with dashes won't become options (when ${{ inputs.glob && '*.txt' || '' }} is \"*.txt\")",
            "SC2086: Double quote to prevent globbing and word splitting (when ${{ github.event_name == 'push' && '$HOME' || 'x' }} is \"$HOME\")",
            "SC2086: Double quote to prevent globbing and word splitting",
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
        .map(|finding| finding.message.as_str())
        .filter(|message| message.starts_with("SC1073"))
        .collect();
    assert_eq!(messages.len(), 1, "{findings:?}");
    assert!(
        messages[0].ends_with(" is \"$AU+200B\\\"x\\\\y\")"),
        "{messages:?}"
    );
}

#[test]
fn default_shell_detection_matches_the_go_fixture() {
    let positions = lines_and_columns(include_str!(
        "testdata/shellcheck/default_shell_detection.yaml"
    ));
    assert_eq!(
        positions,
        [
            (15, 14),
            (15, 23),
            (20, 14),
            (20, 23),
            (30, 14),
            (30, 23),
            (42, 14),
            (42, 23),
            (47, 14),
            (47, 23),
            (53, 14),
            (53, 23),
        ]
    );
}

#[test]
fn scripts_of_other_shells_are_not_checked_in_the_go_fixtures() {
    for text in [
        include_str!("testdata/shellcheck/job_default_shell_pwsh.yaml"),
        include_str!("testdata/shellcheck/workflow_default_shell_pwsh.yaml"),
        include_str!("testdata/shellcheck/windows_runner_default_shell.yaml"),
    ] {
        assert_eq!(positioned_messages(text), []);
    }
}

#[test]
fn positions_match_the_go_integration_fixture() {
    let messages = positioned_messages(include_str!(
        "testdata/shellcheck/shellcheck_integration.yaml"
    ));
    let simplified: Vec<(u32, u32, &str)> = messages
        .iter()
        .map(|(line, column, message)| (*line, *column, message.as_str()))
        .collect();
    let quote = "SC2086: Double quote to prevent globbing and word splitting";
    assert_eq!(
        simplified,
        [
            (6, 19, quote),
            (10, 21, quote),
            (18, 19, quote),
            (25, 16, quote),
            (30, 16, quote),
            (
                35,
                11,
                "SC2291: Quote repeated spaces to avoid them collapsing into one"
            ),
            (35, 20, quote),
        ]
    );
}

#[test]
fn a_job_container_runs_a_script_without_a_shell_through_sh() {
    let codes = |container: &str| -> Vec<String> {
        workflow_findings(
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
            "shellcheck",
        )
        .into_iter()
        .map(|finding| finding.message)
        .filter(|message| message.starts_with("SC3010"))
        .collect()
    };
    assert_eq!(codes("    container: node:22\n").len(), 1);
    assert_eq!(codes(""), Vec::<String>::new());
    assert_eq!(codes("    container: ''\n"), Vec::<String>::new());
    assert_eq!(
        codes("    container: ${{ inputs.image }}\n"),
        Vec::<String>::new()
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
    assert_eq!(report.rule_defects, []);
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
    assert_eq!(placed, [("echo $1", "SC2154: Placed outside the script")]);
    assert_eq!(
        report.completeness.reasons_for_incompleteness(),
        [
            "rule shellcheck cannot report dataflow findings for a run script, where ShellCheck stopped its dataflow analysis with \"Missing root\" in workflow.yml"
        ]
    );
}
