use actionlint_project_model::{EffectiveShell, UndeterminedShell};
use actionlint_rule_api::StepSettings;
use actionlint_script_analysis::{
    CustomShells, ScriptLanguage, ScriptReaderLanguage, ShellArgumentPlatform, ShellCommandOrigin,
    ShellDialect, ShellInvocation, ShellLanguage, ShellStartup, UnsupportedShellInvocation,
    analyze_shell_invocation, shell_language,
};
use actionlint_workflow_model::{RunnerPlatform, Templated};

const BASH_COMMAND: &str = "bash";
const WINDOWS_DEFAULT_COMMAND: &str = "pwsh";
const CONTAINER_DEFAULT_COMMAND: &str = "sh";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptShell {
    ReadsRunBlockAsScriptFile {
        dialect: ShellDialect,
        startup: ShellStartup,
    },
    StopsBeforeTheScript,
    Unchecked(UncheckedScriptShell),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UncheckedScriptShell {
    UnsupportedInvocation {
        command: String,
        reason: UnsupportedShellInvocation,
    },
    SelectedByExpression,
    RunnerDefaultOnWindows,
    RunnerDefaultOnUndeterminedPlatform,
    Undetermined(UndeterminedShell),
}

pub(crate) fn shell_invocation_of(settings: &StepSettings<'_>) -> ScriptShell {
    posix_shell_invocation(settings.shell, settings.runner.platform)
}

pub fn posix_shell_invocation(
    shell: EffectiveShell<'_>,
    runner_platform: RunnerPlatform,
) -> ScriptShell {
    let platform = shell_argument_platform(runner_platform);
    let (command, invocation) = match shell {
        EffectiveShell::Selected {
            selection: Templated::Literal(selection),
            ..
        } => (
            selection.value.as_str(),
            analyze_shell_invocation(&selection.value, ShellCommandOrigin::Selected, platform),
        ),
        // The runner runs a script without a shell through bash on Linux and macOS.
        //
        // - [`ScriptHandler.cs`, line 201][default-shell]
        //
        // [default-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L201
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        } => (
            BASH_COMMAND,
            analyze_shell_invocation(BASH_COMMAND, ShellCommandOrigin::RunnerDefault, platform),
        ),
        EffectiveShell::JobContainerDefault => (
            CONTAINER_DEFAULT_COMMAND,
            analyze_shell_invocation(
                CONTAINER_DEFAULT_COMMAND,
                ShellCommandOrigin::RunnerDefault,
                ShellArgumentPlatform::Unix,
            ),
        ),
        EffectiveShell::Selected {
            selection: Templated::SingleExpression(_) | Templated::Interpolated(_),
            ..
        } => return ScriptShell::Unchecked(UncheckedScriptShell::SelectedByExpression),
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows,
        } => return ScriptShell::Unchecked(UncheckedScriptShell::RunnerDefaultOnWindows),
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Undetermined,
        } => {
            return ScriptShell::Unchecked(
                UncheckedScriptShell::RunnerDefaultOnUndeterminedPlatform,
            );
        }
        EffectiveShell::Undetermined(reason) => {
            return ScriptShell::Unchecked(UncheckedScriptShell::Undetermined(reason));
        }
    };
    match invocation {
        ShellInvocation::ReadsRunBlockAsScriptFile { dialect, startup } => {
            ScriptShell::ReadsRunBlockAsScriptFile { dialect, startup }
        }
        ShellInvocation::StopsBeforeTheScript(_) => ScriptShell::StopsBeforeTheScript,
        ShellInvocation::Unsupported(reason) => {
            ScriptShell::Unchecked(UncheckedScriptShell::UnsupportedInvocation {
                command: command.to_owned(),
                reason,
            })
        }
    }
}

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
            BASH_COMMAND,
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
            WINDOWS_DEFAULT_COMMAND,
            ShellCommandOrigin::RunnerDefault,
            platform,
            custom_shells,
        ),
        EffectiveShell::JobContainerDefault => command_reader_choice(
            CONTAINER_DEFAULT_COMMAND,
            ShellCommandOrigin::RunnerDefault,
            ShellArgumentPlatform::Unix,
            custom_shells,
        ),
        EffectiveShell::Selected {
            selection: Templated::SingleExpression(_) | Templated::Interpolated(_),
            ..
        } => ScriptReaderChoice::Unread(UncheckedScriptShell::SelectedByExpression),
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Undetermined,
        } => ScriptReaderChoice::Unread(UncheckedScriptShell::RunnerDefaultOnUndeterminedPlatform),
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
    match ScriptReaderLanguage::of_script_language(&language) {
        Some(reader) => ScriptReaderChoice::ReadsTheScriptAs(reader),
        None => ScriptReaderChoice::LanguageWithoutReader {
            command: command.to_owned(),
            language,
        },
    }
}

pub(crate) fn shell_argument_platform(platform: RunnerPlatform) -> ShellArgumentPlatform {
    match platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    }
}
