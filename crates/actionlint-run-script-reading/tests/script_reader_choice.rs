use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::UndeterminedShell;
use actionlint_project_model::step_shells::CustomShell;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_project_model::step_shells::ShellDialect;
use actionlint_project_model::step_shells::ShellInputOtherThanTheScriptFile;
use actionlint_project_model::step_shells::UncheckedScriptShell;
use actionlint_project_model::step_shells::UnknownStepShell;
use actionlint_project_model::step_shells::UnsupportedShellInvocation;
use actionlint_run_script_reading::ScriptReaderChoice;
use actionlint_run_script_reading::ScriptReaderLanguage;
use actionlint_run_script_reading::distinct_script_reader_choices;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;
use indoc::indoc;

fn add_workflow(builder: &mut ProjectBuilder, text: &str) {
    builder
        .add_document(
            "workflow.yml",
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
}

fn add_action_manifest(builder: &mut ProjectBuilder, text: &str) {
    builder
        .add_document(
            "action.yml",
            text,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
}

fn choices_of_each_step(
    builder: ProjectBuilder,
    shells: &CustomShells,
) -> Vec<Vec<ScriptReaderChoice>> {
    let project = builder.build();
    let call_graph = ProjectCallGraph::new(&project);
    call_graph
        .step_sites()
        .iter()
        .map(|site| {
            distinct_script_reader_choices(&call_graph.possible_shells_of_step(site), shells)
        })
        .collect()
}

fn choices(builder: ProjectBuilder, shells: &CustomShells) -> Vec<ScriptReaderChoice> {
    choices_of_each_step(builder, shells)
        .into_iter()
        .map(|choices| {
            let [choice] = choices.try_into().unwrap();
            choice
        })
        .collect()
}

fn reads(language: ScriptReaderLanguage) -> ScriptReaderChoice {
    ScriptReaderChoice::ReadsTheScriptAs(language)
}

fn without_reader(command: &str, language: &str) -> ScriptReaderChoice {
    ScriptReaderChoice::LanguageWithoutReader {
        command: command.to_owned(),
        language: ScriptLanguage::new(language).unwrap(),
    }
}

#[test]
fn the_shell_of_a_step_picks_the_reader_of_its_language() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        indoc! {r#"
            on: push
            jobs:
              linux:
                runs-on: ubuntu-latest
                steps:
                  - run: a
                  - shell: python
                    run: b
                  - shell: powershell -command ". '{0}'"
                    run: c
                  - shell: node {0}
                    run: d
                  - shell: lua {0}
                    run: e
                  - shell: fish {0}
                    run: f
                  - shell: bash -o future-option {0}
                    run: g
                  - shell: bash -c 'g' {0}
                    run: h
                  - shell: ${{ inputs.shell }}
                    run: i
              windows:
                runs-on: windows-latest
                steps:
                  - run: j
                  - shell: cmd
                    run: k
              container:
                runs-on: ubuntu-latest
                container: alpine:3
                steps:
                  - run: l
              unknown:
                runs-on: ${{ inputs.runner }}
                steps:
                  - run: m
        "#},
    );
    add_action_manifest(
        &mut builder,
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: o
        "#},
    );
    let lua = ScriptLanguage::new("lua").unwrap();
    let shells = CustomShells::new(vec![
        CustomShell::new("node {0}", ScriptLanguage::new("javascript").unwrap()),
        CustomShell::new("lua {0}", lua.clone()),
    ]);
    let unsupported = |command: &str, reason| {
        ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation {
            command: command.to_owned(),
            reason,
        })
    };
    similar_asserts::assert_eq!(
        actual: choices(builder, &shells),
        expected: [
            reads(ScriptReaderLanguage::PosixShell(ShellDialect::Bash)),
            reads(ScriptReaderLanguage::Python),
            without_reader("powershell -command \". '{0}'\"", "powershell"),
            reads(ScriptReaderLanguage::JavaScript),
            ScriptReaderChoice::LanguageWithoutReader {
                command: "lua {0}".to_owned(),
                language: lua,
            },
            unsupported("fish {0}", UnsupportedShellInvocation::UnrecognizedInterpreter),
            ScriptReaderChoice::ShellStopsBeforeTheScript,
            unsupported(
                "bash -c 'g' {0}",
                UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(
                    ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath
                )
            ),
            ScriptReaderChoice::Unread(UncheckedScriptShell::UnknownCommand(UnknownStepShell::SelectedByExpression)),
            without_reader("pwsh", "pwsh"),
            without_reader("cmd", "cmd"),
            reads(ScriptReaderLanguage::PosixShell(ShellDialect::Sh)),
            ScriptReaderChoice::Unread(UncheckedScriptShell::UnknownCommand(UnknownStepShell::RunnerDefaultOnUndeterminedPlatform(UndeterminedRunnerPlatform::RunsOnFromAnExpression))),
            ScriptReaderChoice::Unread(UncheckedScriptShell::UnknownCommand(UnknownStepShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell))),
        ]
    );
}

/// GitHub failed a step with `shell: BASH` on ubuntu-slim with "BASH: command not found".
///
/// - [run 51735185031][uppercase-bash]
///
/// [uppercase-bash]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185031
#[test]
fn a_built_in_shell_name_in_another_case_has_no_reader_on_a_linux_runner() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        indoc! {r#"
            on: push
            jobs:
              linux:
                runs-on: ubuntu-slim
                steps:
                  - run: a
                    shell: BASH
                  - run: b
                    shell: BASH -e {0}
                  - run: c
                    shell: PYTHON
              macos:
                runs-on: macos-latest
                steps:
                  - run: d
                    shell: BASH -e {0}
              container:
                runs-on: ubuntu-latest
                container: node:22
                steps:
                  - run: e
                    shell: BASH -e {0}
        "#},
    );
    let shells = CustomShells::new(vec![CustomShell::new(
        "PYTHON",
        ScriptLanguage::new("python").unwrap(),
    )]);
    let bash = reads(ScriptReaderLanguage::PosixShell(ShellDialect::Bash));
    let without_a_program = |command: &str| {
        ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation {
            command: command.to_owned(),
            reason: UnsupportedShellInvocation::UnrecognizedInterpreter,
        })
    };
    similar_asserts::assert_eq!(
        actual: choices(builder, &shells),
        expected: [
            without_a_program("BASH"),
            without_a_program("BASH -e {0}"),
            reads(ScriptReaderLanguage::Python),
            bash.clone(),
            bash,
        ]
    );
}

#[test]
fn a_shell_expression_picks_one_reader_for_each_language_among_its_values() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        indoc! {r#"
            on: push
            jobs:
              matrix:
                strategy:
                  matrix:
                    shell: [bash, 'bash -x {0}', sh, python, pwsh]
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: ${{ matrix.shell }}
                steps:
                  - run: a
        "#},
    );
    add_action_manifest(
        &mut builder,
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: b
                  shell: ${{ inputs.posix == 'true' && 'sh' || 'bash' }}
        "#},
    );
    let bash = reads(ScriptReaderLanguage::PosixShell(ShellDialect::Bash));
    let sh = reads(ScriptReaderLanguage::PosixShell(ShellDialect::Sh));
    similar_asserts::assert_eq!(
        actual: choices_of_each_step(builder, &CustomShells::default()),
        expected: [
            vec![
                bash.clone(),
                sh.clone(),
                reads(ScriptReaderLanguage::Python),
                without_reader("pwsh", "pwsh"),
            ],
            vec![sh, bash],
        ]
    );
}

#[test]
fn an_interpreter_that_runs_a_program_from_its_arguments_reads_no_script_file() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        indoc! {r#"
            on: push
            jobs:
              linux:
                runs-on: ubuntu-latest
                steps:
                  - shell: python -c pass {0}
                    run: a
                  - shell: python -Bc pass {0}
                    run: b
                  - shell: python -m http.server {0}
                    run: c
                  - shell: python -u {0}
                    run: d
                  - shell: node -e "0" {0}
                    run: e
                  - shell: pwsh -Command "Write-Output 1" {0}
                    run: f
                  - shell: pwsh -File {0}
                    run: g
        "#},
    );
    let shells = CustomShells::new(vec![CustomShell::new(
        "node -e \"0\" {0}",
        ScriptLanguage::new("javascript").unwrap(),
    )]);
    let not_read = |command: &str| {
        ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation {
            command: command.to_owned(),
            reason: UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(
                ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption,
            ),
        })
    };
    similar_asserts::assert_eq!(
        actual: choices(builder, &shells),
        expected: [
            not_read("python -c pass {0}"),
            not_read("python -Bc pass {0}"),
            not_read("python -m http.server {0}"),
            reads(ScriptReaderLanguage::Python),
            not_read("node -e \"0\" {0}"),
            not_read("pwsh -Command \"Write-Output 1\" {0}"),
            without_reader("pwsh -File {0}", "pwsh"),
        ]
    );
}
