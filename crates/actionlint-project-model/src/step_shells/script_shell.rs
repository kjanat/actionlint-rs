use crate::step_shells::possible_step_shells::PossibleStepShell;
use crate::step_shells::possible_step_shells::UnknownStepShell;
use crate::step_shells::shell_command_options::ShellCommandOptions;
use crate::step_shells::shell_dialect::ShellDialect;
use crate::step_shells::shell_invocation::ShellInvocation;
use crate::step_shells::shell_invocation::UnsupportedShellInvocation;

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
    UnknownCommand(UnknownStepShell),
}

pub fn posix_shell_invocation(shell: &PossibleStepShell) -> ScriptShell {
    let command = match shell {
        PossibleStepShell::Command(command) => command,
        PossibleStepShell::Unknown(unknown) => {
            return ScriptShell::Unchecked(UncheckedScriptShell::UnknownCommand(*unknown));
        }
    };
    match command.invocation() {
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
                command: command.text.clone(),
                reason,
            })
        }
    }
}
