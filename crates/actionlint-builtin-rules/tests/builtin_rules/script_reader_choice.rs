use actionlint_builtin_rules::{ScriptReaderChoice, UncheckedScriptShell, script_reader_choice};
use actionlint_project_model::{ProjectCallGraph, UndeterminedShell};
use actionlint_run_script_reading::ScriptReaderLanguage;
use actionlint_shell_command_analysis::{
    CustomShell, CustomShells, ScriptLanguage, ShellDialect, ShellInputOtherThanTheScriptFile,
    UnsupportedShellInvocation,
};
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model_queries::{
    RunnerPlatform, UndeterminedRunnerPlatform, runner_knowledge_of_job,
};
use indoc::indoc;

use crate::common::ProjectFixture;

fn choices(fixture: ProjectFixture, shells: &CustomShells) -> Vec<ScriptReaderChoice> {
    let project = fixture.build();
    ProjectCallGraph::new(&project)
        .step_sites()
        .into_iter()
        .map(|site| {
            let platform = match site.owner {
                StepSequenceOwner::Job { job, .. } => runner_knowledge_of_job(job).platform,
                StepSequenceOwner::CompositeAction { .. } => RunnerPlatform::Undetermined(
                    UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller,
                ),
            };
            script_reader_choice(site.effective_shell(), platform, shells)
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
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              linux:
                runs-on: ubuntu-latest
                steps:
                  - run: a
                  - shell: python
                    run: b
                  - shell: PowerShell -command ". '{0}'"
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
    fixture.manifest(
        "action.yml",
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
        actual: choices(fixture, &shells),
        expected: [
            reads(ScriptReaderLanguage::PosixShell(ShellDialect::Bash)),
            reads(ScriptReaderLanguage::Python),
            without_reader("PowerShell -command \". '{0}'\"", "powershell"),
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
            ScriptReaderChoice::Unread(UncheckedScriptShell::SelectedByExpression),
            without_reader("pwsh", "pwsh"),
            without_reader("cmd", "cmd"),
            reads(ScriptReaderLanguage::PosixShell(ShellDialect::Sh)),
            ScriptReaderChoice::Unread(UncheckedScriptShell::RunnerDefaultOnUndeterminedPlatform(
                UndeterminedRunnerPlatform::RunsOnFromAnExpression
            )),
            ScriptReaderChoice::Unread(UncheckedScriptShell::Undetermined(
                UndeterminedShell::CompositeStepWithoutShell
            )),
        ]
    );
}

#[test]
fn an_interpreter_that_runs_a_program_from_its_arguments_reads_no_script_file() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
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
        actual: choices(fixture, &shells),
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
