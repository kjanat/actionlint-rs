use actionlint_project_model::RepositoryFileMode;

use crate::common::{Finding, ProjectFixture, findings, texts};

const RULE: &str = "executable-bit";

const COMPOSITE_RUNS_BAD_SCRIPT: &str = "name: local\ndescription: test\nruns:\n  using: composite\n  steps:\n    - shell: bash\n      run: ./bad.sh\n";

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
    format!(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        shell: python\n        working-directory: scripts\n    steps:\n{}permissions: {{}}\n",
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
        &format!(
            "on: push\njobs:\n  test:\n    runs-on: {runs_on}\n    steps:\n{}",
            indented_steps(steps)
        ),
    );
    findings(&fixture.build(), RULE)
}

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let job = job_findings(
        "ubuntu-latest",
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash",
    );
    let composite = composite_call_findings("- uses: actions/checkout@v6\n- uses: ./local");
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
    let expected = "script \"bad.sh\" runs as a program, and Git records it without the executable bit; run git update-index --chmod=+x -- \"bad.sh\", or call its interpreter";
    assert_eq!(job[0].message, expected);
    assert_eq!(composite[0].message, expected);
}

#[test]
fn composite_call_cases_from_the_go_implementation() {
    let cases: &[(&str, &str, bool)] = &[
        (
            "true expression call",
            "- uses: actions/checkout@v6\n- uses: ./local\n  if: ${{ true }}",
            true,
        ),
        (
            "skipped call",
            "- uses: actions/checkout@v6\n- uses: ./local\n  if: false",
            false,
        ),
        (
            "skipped expression call",
            "- uses: actions/checkout@v6\n- uses: ./local\n  if: ${{ false }}",
            false,
        ),
        (
            "conditional call",
            "- uses: actions/checkout@v6\n- uses: ./local\n  if: github.event_name == 'push'",
            true,
        ),
        (
            "conditional repository call",
            "- uses: actions/checkout@v6\n- uses: ./local\n  if: github.event.repository.name",
            true,
        ),
        ("no checkout", "- uses: ./local", false),
        (
            "earlier chmod",
            "- uses: actions/checkout@v6\n- run: chmod +x bad.sh\n  shell: bash\n  working-directory: .\n- uses: ./local",
            false,
        ),
        (
            "startup env",
            "- uses: actions/checkout@v6\n- uses: ./local\n  env:\n    BASH_ENV: setup.sh",
            false,
        ),
        (
            "caller PATH",
            "- uses: actions/checkout@v6\n- uses: ./local\n  env: {PATH: /usr/bin}",
            true,
        ),
        (
            "caller PATH and startup script",
            "- uses: actions/checkout@v6\n- uses: ./local\n  env: {PATH: /usr/bin, BASH_ENV: setup.sh}",
            false,
        ),
        (
            "background",
            "- uses: actions/checkout@v6\n- uses: ./local\n  background: true",
            false,
        ),
        (
            "background false",
            "- uses: actions/checkout@v6\n- uses: ./local\n  background: false",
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
        &composite_fixture_workflow(
            "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  working-directory: .",
        ),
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
        "on: push\ndefaults:\n  run:\n    working-directory: scripts\njobs:\n  python:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        shell: python\n    steps:\n      - uses: actions/checkout@v6\n      - run: ./bad.sh\n  bash:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        shell: bash\n    steps:\n      - uses: actions/checkout@v6\n      - run: ./bad.sh\n",
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.starts_with("script \"scripts/bad.sh\""));
}

#[test]
fn the_runner_default_shell_on_linux_runs_scripts_directly() {
    let findings = job_findings(
        "ubuntu-24.04",
        "- uses: actions/checkout@v6\n- run: |\n    # build\n    echo start\n    ./scripts/../bad.sh --flag value",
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
    let run_bad = "- run: ./bad.sh\n  shell: bash";
    let with_checkout = |checkout: &str| format!("{checkout}\n{run_bad}");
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
        &with_checkout("- uses: actions/checkout@v6\n  with:\n    repository: other/repository")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  with:\n    path: elsewhere")
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout(
            "- uses: actions/checkout@v6\n  with:\n    path: ''\n    clean: 'True'\n    fetch-depth: 0"
        )
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  with:\n    clean: false")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  with: ${{ fromJSON('{}') }}")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  if: github.ref == 'main'")
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  if: true")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  continue-on-error: true")
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  continue-on-error: false")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  env:\n    GIT_DIR: /tmp")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  env:\n    ${{ 'GIT_DIR' }}: /tmp")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n  background: true")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n- uses: actions/setup-node@v4")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/setup-node@v4\n- uses: actions/checkout@v6")
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n- uses: actions/setup-node@v4\n  if: false")
    ));
    assert!(reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n- wait-all: true")
    ));
    assert!(!reported(
        "ubuntu-latest",
        &with_checkout("- uses: actions/checkout@v6\n- run: echo hi")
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
        &with_checkout("- parallel:\n    - uses: actions/checkout@v6")
    ));
}

#[test]
fn the_script_must_be_the_first_command_and_plain() {
    let reported = |run: &str| {
        !job_findings(
            "ubuntu-latest",
            &format!(
                "- uses: actions/checkout@v6\n- shell: bash\n  run: |\n{}",
                run.lines()
                    .map(|line| format!("    {line}\n"))
                    .collect::<String>()
            ),
        )
        .is_empty()
    };
    assert!(reported("./bad.sh"));
    assert!(reported(":\ntrue\necho ok\n./bad.sh"));
    assert!(!reported("./good.sh"));
    assert!(!reported("./link.sh"));
    assert!(!reported("./untracked.sh"));
    assert!(!reported("./good.sh\n./bad.sh"));
    assert!(!reported("cd scripts\n./bad.sh"));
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
    assert!(reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: sh"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: pwsh"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash -e {0}"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  env:\n    BASH_FUNC_x%%: () { :; }"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  env:\n    LD_LIBRARY_PATH: ''"
    ));
    assert!(reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  env:\n    BASH_ENV: ''"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  env:\n    BASH_ENV: ${{ vars.ENV }}"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  env: ${{ fromJSON('{}') }}"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  working-directory: ${{ github.workspace }}"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  working-directory: /tmp"
    ));
    assert!(reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  working-directory: scripts"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh ${{ inputs.x }}\n  shell: bash"
    ));
}

#[test]
fn jobs_with_containers_services_or_callers_are_skipped() {
    let workflow = |head: &str, job: &str| {
        let mut fixture = ProjectFixture::new();
        add_executable_fixture_files(&mut fixture);
        fixture.workflow(
            "workflow.yml",
            &format!(
                "{head}jobs:\n  test:\n    runs-on: ubuntu-latest\n{job}    steps:\n      - uses: actions/checkout@v6\n      - run: ./bad.sh\n        shell: bash\n"
            ),
        );
        findings(&fixture.build(), RULE).len()
    };
    assert_eq!(workflow("on: push\n", ""), 1);
    assert_eq!(workflow("on: push\n", "    container: node:20\n"), 0);
    assert_eq!(
        workflow(
            "on: push\n",
            "    services:\n      redis:\n        image: redis\n"
        ),
        0
    );
    assert_eq!(workflow("on: workflow_call\n", ""), 0);
    assert_eq!(workflow("on: push\nenv:\n  GIT_DIR: /tmp\n", ""), 0);
    assert_eq!(workflow("on: push\n", "    env:\n      BASH_ENV: x\n"), 0);
    assert_eq!(
        workflow(
            "on: push\n",
            "    defaults:\n      run: ${{ fromJSON('{}') }}\n"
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
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: actions/checkout@v6\n    - shell: bash\n      run: ./bad.sh\n",
    );
    assert_eq!(findings(&standalone.build(), RULE), []);

    let mut nested = ProjectFixture::new();
    add_executable_fixture_files(&mut nested);
    let workflow = nested.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v6\n      - uses: ./outer\n",
    );
    let outer_caller = nested.caller_steps(workflow, "./outer")[0];
    let outer = nested.manifest_called_by(
        "outer/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./inner\n      if: false\n    - uses: ./inner\n",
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
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n",
    );
    let caller = fixture.caller_steps(workflow, "./local")[0];
    fixture.manifest_called_by(
        "local/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: actions/checkout@v6\n    - shell: bash\n      run: ./scripts/bad.sh\n      working-directory: .\n",
        caller,
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.starts_with("script \"scripts/bad.sh\""));
}

#[test]
fn undetermined_shells_directories_and_earlier_actions_stop_the_rule() {
    let reported = |steps: &str| !job_findings("ubuntu-latest", steps).is_empty();
    assert!(!reported(
        "- uses: actions/checkout@v6\n- uses: ./other\n- run: ./bad.sh\n  shell: bash"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n  with:\n    ${{ inputs.name }}: elsewhere\n- run: ./bad.sh\n  shell: bash"
    ));
    assert!(!reported(
        "- uses: actions/checkout@v6\n- run: ./bad.sh\n  shell: bash\n  working-directory: ~/scripts"
    ));
    let mut fixture = ProjectFixture::new();
    add_executable_fixture_files(&mut fixture);
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    defaults:\n      run: ${{ fromJSON('{}') }}\n    steps:\n      - uses: actions/checkout@v6\n      - run: ./bad.sh\n",
    );
    assert_eq!(findings(&fixture.build(), RULE), []);
    let mut composite = ProjectFixture::new();
    add_executable_fixture_files(&mut composite);
    let workflow = composite.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v6\n      - uses: ./local\n",
    );
    let caller = composite.caller_steps(workflow, "./local")[0];
    composite.manifest_called_by(
        "local/action.yml",
        "name: n\ndescription: d\ninputs:\n  shell: {}\nruns:\n  using: composite\n  steps:\n    - shell: ${{ inputs.shell }}\n      run: ./bad.sh\n",
        caller,
    );
    assert_eq!(findings(&composite.build(), RULE), []);
}

#[test]
fn a_script_line_that_differs_from_its_source_is_reported_at_the_whole_script() {
    let findings = job_findings(
        "ubuntu-latest",
        "- uses: actions/checkout@v6\n- run: \"./bad.sh\\targ\"\n  shell: bash",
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
