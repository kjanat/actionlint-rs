use actionlint_project_model::EffectiveShell;
use actionlint_project_model::step_shells::{
    CustomShells, DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER,
    DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS, DEFAULT_SHELL_COMMAND_ON_WINDOWS, ScriptLanguage,
    ShellArgumentPlatform, ShellCommandOrigin, ShellInputOtherThanTheScriptFile, ShellInvocation,
    ShellLanguage, UncheckedScriptShell, UnsupportedShellInvocation, analyze_shell_invocation,
    interpreter_reads_the_script_file, shell_argument_platform, shell_language,
};
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model_queries::RunnerPlatform;

use crate::script_reading::ScriptReaderLanguage;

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
    shell: EffectiveShell<'_>,
    runner_platform: RunnerPlatform,
    custom_shells: &CustomShells,
) -> ScriptReaderChoice {
    let platform = shell_argument_platform(runner_platform);
    match shell {
        EffectiveShell::Selected {
            selection: Templated::Literal(selection),
            ..
        } => command_reader_choice(
            &selection.value,
            ShellCommandOrigin::Selected,
            platform,
            custom_shells,
        ),
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        } => command_reader_choice(
            DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS,
            ShellCommandOrigin::RunnerDefault,
            platform,
            custom_shells,
        ),
        // The runner runs a script without a shell through pwsh on Windows.
        //
        // - [`ScriptHandler.cs`, line 190][windows-default-shell]
        //
        // [windows-default-shell]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/ScriptHandler.cs#L190
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows,
        } => command_reader_choice(
            DEFAULT_SHELL_COMMAND_ON_WINDOWS,
            ShellCommandOrigin::RunnerDefault,
            platform,
            custom_shells,
        ),
        EffectiveShell::JobContainerDefault => command_reader_choice(
            DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER,
            ShellCommandOrigin::RunnerDefault,
            ShellArgumentPlatform::Unix,
            custom_shells,
        ),
        EffectiveShell::Selected {
            selection: Templated::SingleExpression(_) | Templated::Interpolated(_),
            ..
        } => ScriptReaderChoice::Unread(UncheckedScriptShell::SelectedByExpression),
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Undetermined(reason),
        } => ScriptReaderChoice::Unread(UncheckedScriptShell::RunnerDefaultOnUndeterminedPlatform(
            reason,
        )),
        EffectiveShell::Undetermined(reason) => {
            ScriptReaderChoice::Unread(UncheckedScriptShell::Undetermined(reason))
        }
    }
}

fn command_reader_choice(
    command: &str,
    origin: ShellCommandOrigin,
    platform: ShellArgumentPlatform,
    custom_shells: &CustomShells,
) -> ScriptReaderChoice {
    let unrecognized = || {
        ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation {
            command: command.to_owned(),
            reason: UnsupportedShellInvocation::UnrecognizedInterpreter,
        })
    };
    let language = match shell_language(command, custom_shells) {
        ShellLanguage::BuiltinShell(language) if language.sh_family_dialect().is_some() => {
            return match analyze_shell_invocation(command, origin, platform) {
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
