use actionlint_semantic::shells::PossibleStepShell;
use actionlint_semantic::shells::ScriptShell;
use actionlint_semantic::shells::posix_shell_invocation;

pub(crate) fn shell_command_options_stop_the_script_commands(shell: &PossibleStepShell) -> bool {
    match posix_shell_invocation(shell) {
        ScriptShell::ReadsRunBlockAsScriptFile {
            shell_command_options,
            ..
        } => shell_command_options.stop_the_script_commands(),
        ScriptShell::StopsBeforeTheScript | ScriptShell::Unchecked(_) => false,
    }
}
