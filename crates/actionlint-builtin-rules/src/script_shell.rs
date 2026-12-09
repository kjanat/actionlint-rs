use actionlint_rule_api::StepSettings;
use actionlint_script_analysis::{
    ShellArgumentPlatform, ShellCommandOrigin, ShellDialect, ShellInvocation, ShellStartup,
    analyze_shell_invocation,
};
use actionlint_semantic_facts::{EffectiveShell, RunnerPlatform};
use actionlint_workflow_model::Templated;

const BASH_COMMAND: &str = "bash";
const CONTAINER_DEFAULT_COMMAND: &str = "sh";

pub(crate) fn shell_invocation_of(
    settings: &StepSettings<'_>,
) -> Option<(ShellDialect, ShellStartup)> {
    let platform = match settings.runner.platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    };
    let invocation = match settings.shell {
        EffectiveShell::Selected {
            selection: Templated::Literal(selection),
            ..
        } => analyze_shell_invocation(&selection.value, ShellCommandOrigin::Selected, platform),
        // The runner runs a script without a shell through bash on Linux and macOS.
        //
        // - [`ScriptHandler.cs`, line 201][default-shell]
        //
        // [default-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L201
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        } => analyze_shell_invocation(BASH_COMMAND, ShellCommandOrigin::RunnerDefault, platform),
        EffectiveShell::JobContainerDefault => analyze_shell_invocation(
            CONTAINER_DEFAULT_COMMAND,
            ShellCommandOrigin::RunnerDefault,
            ShellArgumentPlatform::Unix,
        ),
        EffectiveShell::Selected { .. }
        | EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows | RunnerPlatform::Undetermined,
        }
        | EffectiveShell::Undetermined => return None,
    };
    match invocation {
        ShellInvocation::ReadsRunBlockAsScriptFile { dialect, startup } => Some((dialect, startup)),
        ShellInvocation::Unsupported(_) => None,
    }
}
