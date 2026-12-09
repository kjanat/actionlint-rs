use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_project_model::{
    RepositoryFileMode, RepositoryFileModes, UnavailableRepositoryFileModes,
};
use indoc::{formatdoc, indoc};

use crate::common::{Finding, ProjectFixture, findings, texts};

const RULE: &str = "executable-bit";

const COMPOSITE_RUNS_BAD_SCRIPT: &str = indoc! {r#"
    name: local
    description: test
    runs:
      using: composite
      steps:
        - shell: bash
          run: ./bad.sh
"#};

fn add_executable_fixture_files(fixture: &mut ProjectFixture) {
    for (path, mode) in [
        ("bad.sh", RepositoryFileMode::NonExecutableFile),
        ("good.sh", RepositoryFileMode::ExecutableFile),
        ("scripts/bad.sh", RepositoryFileMode::NonExecutableFile),
        ("scripts/good.sh", RepositoryFileMode::ExecutableFile),
        ("link.sh", RepositoryFileMode::SymbolicLink),
    ] {
        fixture.repository_file(path, mode);
    }
}

fn indented_steps(steps: &str) -> String {
    steps
        .lines()
        .map(|line| format!("      {line}\n"))
        .collect()
}

fn composite_fixture_workflow(steps: &str) -> String {
    formatdoc!(
        r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: python
                    working-directory: scripts
                steps:
            {}permissions: {{}}
        "#,
        indented_steps(steps)
    )
}

fn composite_call_findings(steps: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    add_executable_fixture_files(&mut fixture);
    let workflow = fixture.workflow(
        ".github/workflows/composite.yml",
        &composite_fixture_workflow(steps),
    );
    let callers = fixture.caller_steps(workflow, "./local");
    let manifest =
        fixture.manifest_called_by("local/action.yml", COMPOSITE_RUNS_BAD_SCRIPT, callers[0]);
    fixture.resolve_all_to_manifest("./local", manifest, "local");
    findings(&fixture.build(), RULE)
}

fn job_findings(runs_on: &str, steps: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    add_executable_fixture_files(&mut fixture);
    fixture.workflow(
        "workflow.yml",
        &formatdoc!(
            r#"
                on: push
                jobs:
                  test:
                    runs-on: {runs_on}
                    steps:
                {}"#,
            indented_steps(steps)
        ),
    );
    findings(&fixture.build(), RULE)
}

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let job = job_findings(
        "ubuntu-latest",
        indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash"#},
    );
    let composite = composite_call_findings(indoc! {r#"
        - uses: actions/checkout@v6
        - uses: ./local"#});
    assert_eq!(
        texts(&job),
        [("workflow.yml", "script-without-executable-bit", "./bad.sh")]
    );
    assert_eq!(
        texts(&composite),
        [(
            "local/action.yml",
            "script-without-executable-bit",
            "./bad.sh"
        )]
    );
    let statement =
        "script \"bad.sh\" runs as a program, and Git records it without the executable bit";
    let help = Some("run git update-index --chmod=+x -- \"bad.sh\", or call its interpreter");
    assert_eq!(job[0].message, statement);
    assert_eq!(job[0].help.as_deref(), help);
    assert_eq!(composite[0].message, statement);
    assert_eq!(composite[0].help.as_deref(), help);
}

#[test]
fn composite_call_cases_from_the_go_implementation() {
    let cases: &[(&str, &str, bool)] = &[
        (
            "true expression call",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  if: ${{ true }}"#},
            true,
        ),
        (
            "skipped call",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  if: false"#},
            false,
        ),
        (
            "skipped expression call",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  if: ${{ false }}"#},
            false,
        ),
        (
            "conditional call",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  if: github.event_name == 'push'"#},
            true,
        ),
        (
            "conditional repository call",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  if: github.event.repository.name"#},
            true,
        ),
        ("no checkout", "- uses: ./local", false),
        (
            "earlier chmod",
            indoc! {r#"
                - uses: actions/checkout@v6
                - run: chmod +x bad.sh
                  shell: bash
                  working-directory: .
                - uses: ./local"#},
            false,
        ),
        (
            "startup env",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  env:
                    BASH_ENV: setup.sh"#},
            false,
        ),
        (
            "caller PATH",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  env: {PATH: /usr/bin}"#},
            true,
        ),
        (
            "caller PATH and startup script",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  env: {PATH: /usr/bin, BASH_ENV: setup.sh}"#},
            false,
        ),
        (
            "background",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  background: true"#},
            false,
        ),
        (
            "background false",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  background: false"#},
            true,
        ),
    ];
    for (name, steps, reported) in cases {
        let findings = composite_call_findings(steps);
        assert_eq!(!findings.is_empty(), *reported, "{name}: {findings:?}");
    }
}

#[test]
fn workflow_case_from_the_go_implementation() {
    let mut fixture = ProjectFixture::new();
    add_executable_fixture_files(&mut fixture);
    fixture.workflow(
        ".github/workflows/composite.yml",
        &composite_fixture_workflow(indoc! {r#"
                - uses: actions/checkout@v6
                - run: ./bad.sh
                  shell: bash
                  working-directory: ."#}),
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].text, "./bad.sh");
}

#[test]
fn job_defaults_select_shell_and_working_directory() {
    let mut fixture = ProjectFixture::new();
    add_executable_fixture_files(&mut fixture);
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            defaults:
              run:
                working-directory: scripts
            jobs:
              python:
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: python
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              bash:
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: bash
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
        "#},
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.starts_with("script \"scripts/bad.sh\""));
}

#[test]
fn the_runner_default_shell_on_linux_runs_scripts_directly() {
    let findings = job_findings(
        "ubuntu-24.04",
        indoc! {r#"
            - uses: actions/checkout@v6
            - run: |
                # build
                echo start
                ./scripts/../bad.sh --flag value"#},
    );
    assert_eq!(
        texts(&findings),
        [(
            "workflow.yml",
            "script-without-executable-bit",
            "./scripts/../bad.sh"
        )]
    );
}

#[test]
fn only_unmodified_checkouts_on_hosted_unix_runners_count() {
    let reported = |runs_on: &str, steps: &str| !job_findings(runs_on, steps).is_empty();
    let run_bad = indoc! {r#"
        - run: ./bad.sh
          shell: bash"#};
    let with_checkout = |checkout: &str| {
        formatdoc!(
            r#"
        {checkout}
        {run_bad}"#
        )
    };
    assert!(reported(
        "macos-latest",
        &with_checkout("- uses: actions/checkout@v6")
    ));
    assert!(!reported(
        "windows-latest",
        &with_checkout("- uses: actions/checkout@v6")
    ));
    assert!(!reported(
        "[self-hosted, linux]",
        &with_checkout("- uses: actions/checkout@v6")
    ));
    assert!(!reported("ubuntu-latest", run_bad));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              with:
                repository: other/repository"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              with:
                path: elsewhere"#})
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
                - uses: actions/checkout@v6
                  with:
                    path: ''
                    clean: 'True'
                    fetch-depth: 0"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              with:
                clean: false"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              with: ${{ fromJSON('{}') }}"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              if: github.ref == 'main'"#})
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              if: true"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              continue-on-error: true"#})
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              continue-on-error: false"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              env:
                GIT_DIR: /tmp"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              env:
                ${{ 'GIT_DIR' }}: /tmp"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
              background: true"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
            - uses: actions/setup-node@v4"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/setup-node@v4
            - uses: actions/checkout@v6"#})
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
            - uses: actions/setup-node@v4
              if: false"#})
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
            - wait-all: true"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - uses: actions/checkout@v6
            - run: echo hi"#})
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: other/checkout@v6")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout/sub@v6")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout(indoc! {r#"
            - parallel:
                - uses: actions/checkout@v6"#})
    ));
}

#[test]
fn the_script_must_be_the_first_command_and_plain() {
    let reported = |run: &str| {
        !job_findings(
            "ubuntu-latest",
            &formatdoc!(
                r#"
                    - uses: actions/checkout@v6
                    - shell: bash
                      run: |
                    {}"#,
                run.lines()
                    .map(|line| format!("    {line}\n"))
                    .collect::<String>()
            ),
        )
        .is_empty()
    };
    assert!(reported("./bad.sh"));
    assert!(reported(indoc! {r#"
        :
        true
        echo ok
        ./bad.sh"#}));
    assert!(!reported("./good.sh"));
    assert!(!reported("./link.sh"));
    assert!(!reported("./untracked.sh"));
    assert!(!reported(indoc! {r#"
        ./good.sh
        ./bad.sh"#}));
    assert!(!reported(indoc! {r#"
        cd scripts
        ./bad.sh"#}));
    assert!(!reported("./bad.sh > out.txt"));
    assert!(!reported("./bad.sh $HOME"));
    assert!(!reported("FOO=bar/baz ./bad.sh"));
    assert!(!reported("/usr/bin/bad.sh"));
    assert!(!reported("../bad.sh"));
    assert!(!reported("-x/bad.sh"));
    assert!(!reported("bad.sh"));
    assert!(!reported(""));
}

#[test]
fn shells_environments_and_directories_outside_the_model_are_skipped() {
    let reported = |steps: &str| !job_findings("ubuntu-latest", steps).is_empty();
    assert!(reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: sh"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: pwsh"#}));
    assert!(reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash -e {0}"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash -n {0}"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash -c {0}"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              env:
                BASH_FUNC_x%%: () { :; }"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              env:
                LD_LIBRARY_PATH: ''"#}));
    assert!(reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              env:
                BASH_ENV: ''"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              env:
                BASH_ENV: ${{ vars.ENV }}"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              env: ${{ fromJSON('{}') }}"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              working-directory: ${{ github.workspace }}"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              working-directory: /tmp"#}));
    assert!(reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              working-directory: scripts"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh ${{ inputs.x }}
              shell: bash"#}));
}

#[test]
fn jobs_with_containers_services_or_callers_are_skipped() {
    let workflow = |head: &str, job: &str| {
        let mut fixture = ProjectFixture::new();
        add_executable_fixture_files(&mut fixture);
        fixture.workflow(
            "workflow.yml",
            &formatdoc!(
                r#"
                    {head}jobs:
                      test:
                        runs-on: ubuntu-latest
                    {job}    steps:
                          - uses: actions/checkout@v6
                          - run: ./bad.sh
                            shell: bash
                "#
            ),
        );
        findings(&fixture.build(), RULE).len()
    };
    assert_eq!(workflow("on: push\n", ""), 1);
    assert_eq!(workflow("on: push\n", "    container: node:20\n"), 0);
    assert_eq!(
        workflow(
            "on: push\n",
            concat!(
                "    services:\n",
                "      redis:\n",
                "        image: redis\n",
            )
        ),
        0
    );
    assert_eq!(workflow("on: workflow_call\n", ""), 0);
    assert_eq!(
        workflow(
            indoc! {r#"
        on: push
        env:
          GIT_DIR: /tmp
    "#},
            ""
        ),
        0
    );
    assert_eq!(
        workflow("on: push\n", concat!("    env:\n", "      BASH_ENV: x\n",)),
        0
    );
    assert_eq!(
        workflow(
            "on: push\n",
            concat!("    defaults:\n", "      run: ${{ fromJSON('{}') }}\n",)
        ),
        0
    );
}

#[test]
fn standalone_and_nested_composite_actions() {
    let mut standalone = ProjectFixture::new();
    add_executable_fixture_files(&mut standalone);
    standalone.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: actions/checkout@v6
                - shell: bash
                  run: ./bad.sh
        "#},
    );
    assert_eq!(findings(&standalone.build(), RULE), []);

    let mut nested = ProjectFixture::new();
    add_executable_fixture_files(&mut nested);
    let workflow = nested.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./outer
        "#},
    );
    let outer_caller = nested.caller_steps(workflow, "./outer")[0];
    let outer = nested.manifest_called_by(
        "outer/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: ./inner
                  if: false
                - uses: ./inner
        "#},
        outer_caller,
    );
    let inner_callers = nested.caller_steps(outer, "./inner");
    nested.manifest_called_by(
        "inner/action.yml",
        COMPOSITE_RUNS_BAD_SCRIPT,
        inner_callers[1],
    );
    let findings = findings(&nested.build(), RULE);
    assert_eq!(
        texts(&findings),
        [(
            "inner/action.yml",
            "script-without-executable-bit",
            "./bad.sh"
        )]
    );
}

#[test]
fn composite_steps_inside_the_action_see_its_own_checkout() {
    let mut fixture = ProjectFixture::new();
    add_executable_fixture_files(&mut fixture);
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
                - uses: actions/checkout@v6
                - shell: bash
                  run: ./scripts/bad.sh
                  working-directory: .
        "#},
        caller,
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.starts_with("script \"scripts/bad.sh\""));
}

#[test]
fn undetermined_shells_directories_and_earlier_actions_stop_the_rule() {
    let reported = |steps: &str| !job_findings("ubuntu-latest", steps).is_empty();
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - uses: ./other
            - run: ./bad.sh
              shell: bash"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
              with:
                ${{ inputs.name }}: elsewhere
            - run: ./bad.sh
              shell: bash"#}));
    assert!(!reported(indoc! {r#"
            - uses: actions/checkout@v6
            - run: ./bad.sh
              shell: bash
              working-directory: ~/scripts"#}));
    let mut fixture = ProjectFixture::new();
    add_executable_fixture_files(&mut fixture);
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                defaults:
                  run: ${{ fromJSON('{}') }}
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
        "#},
    );
    assert_eq!(findings(&fixture.build(), RULE), []);
    let mut composite = ProjectFixture::new();
    add_executable_fixture_files(&mut composite);
    let workflow = composite.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./local
        "#},
    );
    let caller = composite.caller_steps(workflow, "./local")[0];
    composite.manifest_called_by(
        "local/action.yml",
        indoc! {r#"
            name: n
            description: d
            inputs:
              shell: {}
            runs:
              using: composite
              steps:
                - shell: ${{ inputs.shell }}
                  run: ./bad.sh
        "#},
        caller,
    );
    assert_eq!(findings(&composite.build(), RULE), []);
}

#[test]
fn a_script_line_that_differs_from_its_source_is_reported_at_the_whole_script() {
    let findings = job_findings(
        "ubuntu-latest",
        indoc! {r#"
            - uses: actions/checkout@v6
            - run: "./bad.sh\targ"
              shell: bash"#},
    );
    assert_eq!(
        texts(&findings),
        [(
            "workflow.yml",
            "script-without-executable-bit",
            "\"./bad.sh\\targ\""
        )]
    );
}

#[test]
fn scripts_the_rule_cannot_judge_are_noted_by_reason() {
    let mut fixture = ProjectFixture::new();
    add_executable_fixture_files(&mut fixture);
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              unix:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh $HOME
              computed-shell:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
                    shell: ${{ inputs.shell }}
              sh-option:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
                    shell: sh -o pipefail {0}
              computed-directory:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
                    working-directory: ${{ inputs.directory }}
              untracked:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: ./untracked.sh
              startup:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
                    env:
                      BASH_ENV: setup.sh
              unknown-runner:
                runs-on: ${{ inputs.runner }}
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              self-hosted:
                runs-on: [self-hosted, linux]
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              computed-defaults:
                runs-on: ubuntu-latest
                defaults:
                  run: ${{ fromJSON(inputs.defaults) }}
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              computed-container:
                runs-on: ubuntu-latest
                container: ${{ inputs.image }}
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              windows:
                runs-on: windows-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
        "#},
    );
    let reasons = analyze(&fixture.build(), &builtin_rule_set().unwrap())
        .completeness
        .reasons_for_incompleteness();
    let notes: Vec<&str> = reasons
        .iter()
        .map(String::as_str)
        .filter(|reason| reason.starts_with("rule executable-bit "))
        .collect();
    assert_eq!(
        notes,
        [
            "rule executable-bit cannot check the script \"./bad.sh\", whose command line holds words the rule does not parse in workflow.yml",
            "rule executable-bit cannot check the script \"./bad.sh\", whose shell holds an expression in workflow.yml",
            "rule executable-bit cannot check the script \"./bad.sh\", under shell \"sh -o pipefail {0}\", whose arguments are undetermined in workflow.yml",
            "rule executable-bit cannot check the script \"./bad.sh\", from a working directory written as an expression in workflow.yml",
            "rule executable-bit cannot check the script \"./untracked.sh\", whose Git file mode was not recorded in workflow.yml",
            "rule executable-bit cannot check the script \"./bad.sh\", whose environment may run shell startup code in workflow.yml",
            "rule executable-bit cannot check the script \"./bad.sh\", on a runner of unknown platform in workflow.yml",
            "rule executable-bit cannot check the script \"./bad.sh\", whose checkout state before the step is undetermined in workflow.yml",
            "rule executable-bit cannot check the script \"./bad.sh\", under run defaults written as an expression in workflow.yml",
            "rule executable-bit cannot check the script \"./bad.sh\", in a job whose container image is an expression or missing in workflow.yml",
        ]
    );
}

#[test]
fn an_untracked_script_is_noted_only_where_git_file_modes_are_missing() {
    let notes = |modes: RepositoryFileModes| {
        let mut fixture = ProjectFixture::new();
        add_executable_fixture_files(&mut fixture);
        fixture.repository_file_modes(modes);
        fixture.workflow(
            "workflow.yml",
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v6
                      - run: ./untracked.sh
            "#},
        );
        analyze(&fixture.build(), &builtin_rule_set().unwrap())
            .completeness
            .reasons_for_incompleteness()
            .to_vec()
    };
    assert_eq!(notes(RepositoryFileModes::RecordedByGit), [] as [String; 0]);
    assert_eq!(
        notes(RepositoryFileModes::Unavailable(
            UnavailableRepositoryFileModes::OutsideGitWorkingTree
        )),
        [
            "rule executable-bit cannot check the script \"./untracked.sh\", whose Git file mode is unknown outside a Git working tree in workflow.yml"
        ]
    );
    assert_eq!(
        notes(RepositoryFileModes::Unavailable(
            UnavailableRepositoryFileModes::GitUnavailable
        )),
        [
            "rule executable-bit cannot check the script \"./untracked.sh\", whose Git file mode is unknown without git in workflow.yml"
        ]
    );
}
