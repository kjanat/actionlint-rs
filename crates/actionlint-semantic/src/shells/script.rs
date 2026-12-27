use crate::shells::dialect::ShellDialect;
use crate::shells::invocation::ShellInvocation;
use crate::shells::invocation::UnsupportedShellInvocation;
use crate::shells::options::ShellCommandOptions;
use crate::shells::possible::PossibleStepShell;
use crate::shells::possible::UnknownStepShell;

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
