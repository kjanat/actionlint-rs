use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model_queries::{RunnerPlatform, UndeterminedRunnerPlatform};

use crate::step_shells::shell_command_options::ShellCommandOptions;
use crate::step_shells::shell_dialect::ShellDialect;
use crate::step_shells::shell_invocation::{
    ShellArgumentPlatform, ShellCommandOrigin, ShellInvocation, UnsupportedShellInvocation,
    analyze_shell_invocation,
};
use crate::step_site_settings::{EffectiveShell, UndeterminedShell};

pub const DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS: &str = "bash";
pub const DEFAULT_SHELL_COMMAND_ON_WINDOWS: &str = "pwsh";
pub const DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER: &str = "sh";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptShell {
    ReadsRunBlockAsScriptFile {
        dialect: ShellDialect,
        shell_command_options: ShellCommandOptions,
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
            DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS,
            analyze_shell_invocation(
                DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS,
                ShellCommandOrigin::RunnerDefault,
                platform,
            ),
        ),
        EffectiveShell::JobContainerDefault => (
            DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER,
            analyze_shell_invocation(
                DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER,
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
            shell_command_options,
        } => ScriptShell::ReadsRunBlockAsScriptFile {
            dialect,
            shell_command_options,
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

pub fn shell_argument_platform(platform: RunnerPlatform) -> ShellArgumentPlatform {
    match platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined(_) => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    }
}
