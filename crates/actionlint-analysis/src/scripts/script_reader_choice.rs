use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::PossibleStepShell;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_project_model::step_shells::ShellInputOtherThanTheScriptFile;
use actionlint_project_model::step_shells::ShellInvocation;
use actionlint_project_model::step_shells::ShellLanguage;
use actionlint_project_model::step_shells::UncheckedScriptShell;
use actionlint_project_model::step_shells::UnsupportedShellInvocation;
use actionlint_project_model::step_shells::interpreter_reads_the_script_file;

use crate::scripts::script_reading::ScriptReaderLanguage;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptReaderChoice {
    ReadsTheScriptAs(ScriptReaderLanguage),
    ShellStopsBeforeTheScript,
    LanguageWithoutReader {
        command: String,
        language: ScriptLanguage,
    },
    Unread(UncheckedScriptShell),
}

pub fn script_reader_choice(
    shell: &PossibleStepShell,
    custom_shells: &CustomShells,
) -> ScriptReaderChoice {
    let command_line = match shell {
        PossibleStepShell::Command(command_line) => command_line,
        PossibleStepShell::Unknown(unknown) => {
            return ScriptReaderChoice::Unread(UncheckedScriptShell::UnknownCommand(*unknown));
        }
    };
    let command = command_line.text.as_str();
    let unrecognized = || {
        ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation {
            command: command.to_owned(),
            reason: UnsupportedShellInvocation::UnrecognizedInterpreter,
        })
    };
    let language = match command_line.language(custom_shells) {
        ShellLanguage::BuiltinShell(language) if language.sh_family_dialect().is_some() => {
            return match command_line.invocation() {
                ShellInvocation::ReadsRunBlockAsScriptFile { dialect, .. } => {
                    ScriptReaderChoice::ReadsTheScriptAs(ScriptReaderLanguage::PosixShell(dialect))
                }
                ShellInvocation::StopsBeforeTheScript(_) => {
                    ScriptReaderChoice::ShellStopsBeforeTheScript
                }
                ShellInvocation::Unsupported(reason) => {
                    ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation {
                        command: command.to_owned(),
                        reason,
                    })
                }
            };
        }
        ShellLanguage::BuiltinShell(language) => language,
        ShellLanguage::CustomShell(custom) => custom.language().clone(),
        ShellLanguage::UnknownCustomShell => return unrecognized(),
    };
    if !interpreter_reads_the_script_file(command) {
        return ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation {
            command: command.to_owned(),
            reason: UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(
                ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption,
            ),
        });
    }
    match ScriptReaderLanguage::of_script_language(&language) {
        Some(reader) => ScriptReaderChoice::ReadsTheScriptAs(reader),
        None => ScriptReaderChoice::LanguageWithoutReader {
            command: command.to_owned(),
            language,
        },
    }
}

pub fn distinct_script_reader_choices(
    shells: &[PossibleStepShell],
    custom_shells: &CustomShells,
) -> Vec<ScriptReaderChoice> {
    let mut choices: Vec<ScriptReaderChoice> = Vec::new();
    for shell in shells {
        let choice = script_reader_choice(shell, custom_shells);
        if !choices.contains(&choice) {
            choices.push(choice);
        }
    }
    choices
}
