use actionlint_project_model::{EffectiveShell, UndeterminedShell};
use actionlint_rule_api::StepSettings;
use actionlint_shell_command_analysis::{
    ShellArgumentPlatform, ShellCommandOrigin, ShellDialect, ShellInvocation, ShellOptionsAtStart,
    UnsupportedShellInvocation, analyze_shell_invocation,
};
use actionlint_workflow_model::{RunnerPlatform, Templated, UndeterminedRunnerPlatform};

const BASH_COMMAND: &str = "bash";
const CONTAINER_DEFAULT_COMMAND: &str = "sh";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptShell {
    ReadsRunBlockAsScriptFile {
        dialect: ShellDialect,
        options_at_start: ShellOptionsAtStart,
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
    RunnerDefaultOnUndeterminedPlatform(UndeterminedRunnerPlatform),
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
            platform: RunnerPlatform::Undetermined(reason),
        } => {
            return ScriptShell::Unchecked(
                UncheckedScriptShell::RunnerDefaultOnUndeterminedPlatform(reason),
            );
        }
        EffectiveShell::Undetermined(reason) => {
            return ScriptShell::Unchecked(UncheckedScriptShell::Undetermined(reason));
        }
    };
    match invocation {
        ShellInvocation::ReadsRunBlockAsScriptFile {
            dialect,
            options_at_start,
        } => ScriptShell::ReadsRunBlockAsScriptFile {
            dialect,
            options_at_start,
        },
        ShellInvocation::StopsBeforeTheScript(_) => ScriptShell::StopsBeforeTheScript,
        ShellInvocation::Unsupported(reason) => {
            ScriptShell::Unchecked(UncheckedScriptShell::UnsupportedInvocation {
                command: command.to_owned(),
                reason,
            })
        }
    }
}

pub(crate) fn shell_argument_platform(platform: RunnerPlatform) -> ShellArgumentPlatform {
    match platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined(_) => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    }
}
