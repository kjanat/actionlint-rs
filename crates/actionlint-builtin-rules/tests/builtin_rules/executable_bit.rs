use actionlint_project_model::Project;
use actionlint_project_model::RepositoryFileMode;
use actionlint_project_model::RepositoryFileModes;
use actionlint_project_model::UnavailableRepositoryFileModes;
use indoc::formatdoc;
use indoc::indoc;

use crate::common::Finding;
use crate::common::OwnedFindingTexts;
use crate::common::OwnedFindingTextsAndUnevaluatedPlaces;
use crate::common::ProjectFixture;
use crate::common::UnevaluatedPlaceParts;
use crate::common::findings;
use crate::common::owned_texts;
use crate::common::texts;
use crate::common::unevaluated_place_parts;
use crate::common::unevaluated_places_naming_rule;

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

fn job_project(runs_on: &str, steps: &str) -> Project {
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
    fixture.build()
}

fn job_findings(runs_on: &str, steps: &str) -> Vec<Finding> {
    findings(&job_project(runs_on, steps), RULE)
}

fn texts_and_notes(project: &Project) -> OwnedFindingTextsAndUnevaluatedPlaces {
    (
        owned_texts(&findings(project, RULE)),
        unevaluated_places_naming_rule(project, RULE),
    )
}

fn script_without_executable_bit(document: &str, text: &str) -> OwnedFindingTexts {
    vec![(
        document.to_owned(),
        "script-without-executable-bit".to_owned(),
        text.to_owned(),
    )]
}

fn note(explanation: &str, location_texts: &[&str]) -> Vec<UnevaluatedPlaceParts> {
    vec![unevaluated_place_parts(
        explanation,
        "workflow.yml",
        location_texts,
    )]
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
    similar_asserts::assert_eq!(
        actual: texts(&job),
        expected: [("workflow.yml", "script-without-executable-bit", "./bad.sh")]
    );
    similar_asserts::assert_eq!(
        actual: texts(&composite),
        expected: [(
            "local/action.yml",
            "script-without-executable-bit",
            "./bad.sh"
        )]
    );
    let statement = "script \"bad.sh\" isn't executable in Git, so this command can't start it";
    let help = Some("run git update-index --chmod=+x -- \"bad.sh\", or call its interpreter");
    similar_asserts::assert_eq!(actual: job[0].message, expected: statement);
    similar_asserts::assert_eq!(actual: job[0].help.as_deref(), expected: help);
    similar_asserts::assert_eq!(actual: composite[0].message, expected: statement);
    similar_asserts::assert_eq!(actual: composite[0].help.as_deref(), expected: help);
}

/// The cases follow `TestCompositeExecutableBit` of the Go implementation.
///
/// - [`composite_scripts_test.go`, line 150][go-cases]
///
/// [go-cases]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/actions/composite_scripts_test.go#L150
#[test]
fn composite_call_cases_from_the_go_implementation() {
    let cases: [(&str, &str, bool); 8] = [
        (
            "true expression call",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  if: ${{ true }}"#},
            true,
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
            "caller PATH",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./local
                  env: {PATH: /usr/bin}"#},
            true,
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
    let actual: Vec<(&str, OwnedFindingTexts)> = cases
        .iter()
        .map(|(name, steps, _)| (*name, owned_texts(&composite_call_findings(steps))))
        .collect();
    let expected: Vec<(&str, OwnedFindingTexts)> = cases
        .iter()
        .map(|(name, _, reported)| {
            let findings = if *reported {
                script_without_executable_bit("local/action.yml", "./bad.sh")
            } else {
                Vec::new()
            };
            (*name, findings)
        })
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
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
    similar_asserts::assert_eq!(
        actual: owned_texts(&findings(&fixture.build(), RULE)),
        expected: script_without_executable_bit(".github/workflows/composite.yml", "./bad.sh")
    );
}

#[test]
fn run_defaults_select_shell_and_working_directory() {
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
                    working-directory: scripts
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              workflow-defaults:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              bash-in-the-workspace:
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
    let in_scripts =
        "script \"scripts/bad.sh\" isn't executable in Git, so this command can't start it";
    let in_the_workspace =
        "script \"bad.sh\" isn't executable in Git, so this command can't start it";
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.text.as_str(), finding.message.as_str()))
            .collect::<Vec<_>>(),
        expected: [
            ("./bad.sh", in_scripts),
            ("./bad.sh", in_scripts),
            ("./bad.sh", in_the_workspace),
        ]
    );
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            "workflow.yml",
            "script-without-executable-bit",
            "./scripts/../bad.sh"
        )]
    );
}

#[test]
fn only_checkouts_on_hosted_unix_runners_count() {
    let checkout_then_script = indoc! {r#"
        - uses: actions/checkout@v6
        - run: ./bad.sh
          shell: bash"#};
    let cases = [
        ("macos-latest", checkout_then_script),
        ("windows-latest", checkout_then_script),
        (
            "ubuntu-latest without a checkout",
            "- run: ./bad.sh\n  shell: bash",
        ),
    ];
    let actual: Vec<(&str, OwnedFindingTexts)> = cases
        .iter()
        .map(|(case, steps)| {
            let runs_on = case.split_once(' ').map_or(*case, |(runs_on, _)| runs_on);
            (*case, owned_texts(&job_findings(runs_on, steps)))
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            (
                "macos-latest",
                script_without_executable_bit("workflow.yml", "./bad.sh"),
            ),
            ("windows-latest", Vec::new()),
            ("ubuntu-latest without a checkout", Vec::new()),
        ]
    );
}

const SCRIPT_AFTER_BUILTIN_COMMANDS: &str = indoc! {r#"
    :
    true
    echo ok
    ./bad.sh"#};

#[test]
fn the_script_must_be_the_first_command_and_plain() {
    let runs = [
        "./bad.sh",
        SCRIPT_AFTER_BUILTIN_COMMANDS,
        "./good.sh",
        "./link.sh",
        "./untracked.sh",
        "./good.sh\n./bad.sh",
        "cd scripts\n./bad.sh",
        "./bad.sh > out.txt",
        "./bad.sh $HOME",
        "FOO=bar/baz ./bad.sh",
        "/usr/bin/bad.sh",
        "../bad.sh",
        "-x/bad.sh",
        "bad.sh",
        "",
    ];
    let actual: Vec<(&str, OwnedFindingTextsAndUnevaluatedPlaces)> = runs
        .iter()
        .map(|run| {
            let steps = formatdoc!(
                r#"
                    - uses: actions/checkout@v6
                    - shell: bash
                      run: |
                    {}"#,
                run.lines()
                    .map(|line| format!("    {line}\n"))
                    .collect::<String>()
            );
            (*run, texts_and_notes(&job_project("ubuntu-latest", &steps)))
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            (
                "./bad.sh",
                (script_without_executable_bit("workflow.yml", "./bad.sh"), Vec::new()),
            ),
            (
                SCRIPT_AFTER_BUILTIN_COMMANDS,
                (script_without_executable_bit("workflow.yml", "./bad.sh"), Vec::new()),
            ),
            ("./good.sh", (Vec::new(), Vec::new())),
            ("./link.sh", (Vec::new(), Vec::new())),
            (
                "./untracked.sh",
                (
                    Vec::new(),
                    note(
                        "cannot check the script \"./untracked.sh\", whose Git file mode was not recorded",
                        &[indoc! {r#"
                            |
                                      ./untracked.sh"#}],
                    ),
                ),
            ),
            ("./good.sh\n./bad.sh", (Vec::new(), Vec::new())),
            ("cd scripts\n./bad.sh", (Vec::new(), Vec::new())),
            (
                "./bad.sh > out.txt",
                (
                    Vec::new(),
                    note(
                        "cannot check the script \"./bad.sh\", whose command line holds words the rule does not parse",
                        &[indoc! {r#"
                            |
                                      ./bad.sh > out.txt"#}],
                    ),
                ),
            ),
            (
                "./bad.sh $HOME",
                (
                    Vec::new(),
                    note(
                        "cannot check the script \"./bad.sh\", whose command line holds words the rule does not parse",
                        &[indoc! {r#"
                            |
                                      ./bad.sh $HOME"#}],
                    ),
                ),
            ),
            ("FOO=bar/baz ./bad.sh", (Vec::new(), Vec::new())),
            ("/usr/bin/bad.sh", (Vec::new(), Vec::new())),
            ("../bad.sh", (Vec::new(), Vec::new())),
            ("-x/bad.sh", (Vec::new(), Vec::new())),
            ("bad.sh", (Vec::new(), Vec::new())),
            ("", (Vec::new(), Vec::new())),
        ]
    );
}

#[test]
fn shells_and_directories_outside_the_model_are_skipped() {
    let cases = [
        "shell: sh",
        "shell: pwsh",
        "shell: bash -e {0}",
        "shell: bash -n {0}",
        "shell: bash -c {0}",
        "shell: bash\nworking-directory: ${{ github.workspace }}",
        "shell: bash\nworking-directory: /tmp",
        "shell: bash\nworking-directory: scripts",
    ];
    let actual: Vec<(&str, OwnedFindingTexts)> = cases
        .iter()
        .map(|settings| {
            let steps = formatdoc!(
                r#"
                    - uses: actions/checkout@v6
                    - run: ./bad.sh
                    {}"#,
                settings
                    .lines()
                    .map(|line| format!("  {line}\n"))
                    .collect::<String>()
            );
            (
                *settings,
                owned_texts(&job_findings("ubuntu-latest", &steps)),
            )
        })
        .collect();
    let reported = || script_without_executable_bit("workflow.yml", "./bad.sh");
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("shell: sh", reported()),
            ("shell: pwsh", Vec::new()),
            ("shell: bash -e {0}", reported()),
            ("shell: bash -n {0}", Vec::new()),
            ("shell: bash -c {0}", Vec::new()),
            ("shell: bash\nworking-directory: ${{ github.workspace }}", Vec::new()),
            ("shell: bash\nworking-directory: /tmp", Vec::new()),
            ("shell: bash\nworking-directory: scripts", reported()),
        ]
    );
    similar_asserts::assert_eq!(
        actual: owned_texts(&job_findings(
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                - run: ./bad.sh ${{ inputs.x }}
                  shell: bash"#},
        )),
        expected: Vec::new()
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
    let standalone = standalone.build();
    similar_asserts::assert_eq!(actual: findings(&standalone, RULE), expected: []);
    similar_asserts::assert_eq!(
        actual: unevaluated_places_naming_rule(&standalone, RULE),
        expected: vec![unevaluated_place_parts(
            "cannot check the script \"./bad.sh\", in a composite action without a known caller",
            "action.yml",
            &["./bad.sh"],
        )]
    );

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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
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
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str()
            ))
            .collect::<Vec<_>>(),
        expected: vec![(
            "local/action.yml",
            "script-without-executable-bit",
            "./scripts/bad.sh",
            "script \"scripts/bad.sh\" isn't executable in Git, so this command can't start it",
        )]
    );
}

#[test]
fn undetermined_shells_directories_and_earlier_actions_stop_the_rule() {
    let job_case = |steps: &str| texts_and_notes(&job_project("ubuntu-latest", steps));
    let computed_defaults = {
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
        texts_and_notes(&fixture.build())
    };
    let computed_composite_shell = {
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
                      - uses: actions/checkout@v6
                      - uses: ./local
            "#},
        );
        let caller = fixture.caller_steps(workflow, "./local")[0];
        fixture.manifest_called_by(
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
        texts_and_notes(&fixture.build())
    };
    let actual: Vec<(&str, OwnedFindingTextsAndUnevaluatedPlaces)> = vec![
        (
            "an earlier local action",
            job_case(indoc! {r#"
                - uses: actions/checkout@v6
                - uses: ./other
                - run: ./bad.sh
                  shell: bash"#}),
        ),
        (
            "a checkout input with a computed name",
            job_case(indoc! {r#"
                - uses: actions/checkout@v6
                  with:
                    ${{ inputs.name }}: elsewhere
                - run: ./bad.sh
                  shell: bash"#}),
        ),
        (
            "a working directory under the home directory",
            job_case(indoc! {r#"
                - uses: actions/checkout@v6
                - run: ./bad.sh
                  shell: bash
                  working-directory: ~/scripts"#}),
        ),
        ("run defaults written as an expression", computed_defaults),
        (
            "a composite shell written as an expression",
            computed_composite_shell,
        ),
    ];
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            (
                "an earlier local action",
                (
                    Vec::new(),
                    note(
                        "cannot check the script \"./bad.sh\", whose checkout state before the step is undetermined",
                        &["./bad.sh"],
                    ),
                ),
            ),
            (
                "a checkout input with a computed name",
                (
                    Vec::new(),
                    note(
                        "cannot check the script \"./bad.sh\", whose checkout state before the step is undetermined",
                        &["./bad.sh"],
                    ),
                ),
            ),
            ("a working directory under the home directory", (Vec::new(), Vec::new())),
            (
                "run defaults written as an expression",
                (
                    Vec::new(),
                    note(
                        "cannot check the script \"./bad.sh\", under run defaults written as an expression",
                        &["./bad.sh"],
                    ),
                ),
            ),
            (
                "a composite shell written as an expression",
                (
                    Vec::new(),
                    vec![unevaluated_place_parts(
                        "cannot check the script \"./bad.sh\", whose shell holds an expression",
                        "local/action.yml",
                        &["./bad.sh"],
                    )],
                ),
            ),
        ]
    );
}

#[test]
fn a_script_is_reported_when_one_value_of_its_shell_runs_it_as_a_program() {
    let reported_under = |shells: &str| {
        let mut fixture = ProjectFixture::new();
        add_executable_fixture_files(&mut fixture);
        fixture.workflow(
            "workflow.yml",
            &formatdoc! {r#"
                on: push
                jobs:
                  test:
                    strategy:
                      matrix:
                        shell: {shells}
                    runs-on: ubuntu-latest
                    defaults:
                      run:
                        shell: ${{{{ matrix.shell }}}}
                    steps:
                      - uses: actions/checkout@v6
                      - run: ./bad.sh
            "#},
        );
        texts_and_notes(&fixture.build())
    };
    let finding = script_without_executable_bit("workflow.yml", "./bad.sh");
    similar_asserts::assert_eq!(
        actual: [
            "[bash, sh]",
            "[python, bash]",
            "[python, pwsh]",
            "['bash --rcfile ${HOME} {0}', 'sh -o pipefail {0}', bash]",
        ]
        .map(reported_under),
        expected: [
            (finding.clone(), Vec::new()),
            (finding.clone(), Vec::new()),
            (Vec::new(), Vec::new()),
            (
                finding,
                note(
                    "cannot check the script \"./bad.sh\", under shell \"sh -o pipefail {0}\", whose arguments are undetermined",
                    &["./bad.sh"],
                ),
            ),
        ]
    );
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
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
              label-without-platform:
                runs-on: my-runner
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              labels-of-two-platforms:
                runs-on: [ubuntu-latest, windows-latest]
                steps:
                  - uses: actions/checkout@v6
                  - run: ./bad.sh
              without-runs-on:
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
    similar_asserts::assert_eq!(
        actual: unevaluated_places_naming_rule(&fixture.build(), RULE),
        expected: vec![
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", whose command line holds words the rule does not parse",
                "workflow.yml",
                &["./bad.sh $HOME"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", whose shell holds an expression",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", under shell \"sh -o pipefail {0}\", whose arguments are undetermined",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", from a working directory written as an expression",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./untracked.sh\", whose Git file mode was not recorded",
                "workflow.yml",
                &["./untracked.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", whose environment may run shell startup code",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", in a job whose runs-on comes from an expression",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", in a job whose runs-on labels name no known platform",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", in a job whose runs-on labels name Windows and Linux or macOS",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", in a job without runs-on",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", whose checkout state before the step is undetermined",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", under run defaults written as an expression",
                "workflow.yml",
                &["./bad.sh"],
            ),
            unevaluated_place_parts(
                "cannot check the script \"./bad.sh\", in a job whose container image is an expression or missing",
                "workflow.yml",
                &["./bad.sh"],
            ),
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
        unevaluated_places_naming_rule(&fixture.build(), RULE)
    };
    similar_asserts::assert_eq!(
        actual: vec![
            ("recorded by Git", notes(RepositoryFileModes::RecordedByGit)),
            (
                "outside a Git working tree",
                notes(RepositoryFileModes::Unavailable(
                    UnavailableRepositoryFileModes::OutsideGitWorkingTree
                )),
            ),
            (
                "without git",
                notes(RepositoryFileModes::Unavailable(
                    UnavailableRepositoryFileModes::GitUnavailable
                )),
            ),
        ],
        expected: vec![
            ("recorded by Git", Vec::new()),
            (
                "outside a Git working tree",
                note(
                    "cannot check the script \"./untracked.sh\", whose Git file mode is unknown outside a Git working tree",
                    &["./untracked.sh"],
                ),
            ),
            (
                "without git",
                note(
                    "cannot check the script \"./untracked.sh\", whose Git file mode is unknown without git",
                    &["./untracked.sh"],
                ),
            ),
        ]
    );
}
