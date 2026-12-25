use actionlint_project_model::step_shells::{ScriptShell, posix_shell_invocation};
use actionlint_rule_analysis::subjects::StepSettings;

pub(crate) fn shell_invocation_of(settings: &StepSettings<'_>) -> ScriptShell {
    posix_shell_invocation(settings.shell, settings.runner.platform)
}

pub(crate) fn shell_command_options_stop_the_script_commands(settings: &StepSettings<'_>) -> bool {
    match shell_invocation_of(settings) {
        ScriptShell::ReadsRunBlockAsScriptFile {
            shell_command_options,
            ..
        } => shell_command_options.stop_the_script_commands(),
        ScriptShell::StopsBeforeTheScript | ScriptShell::Unchecked(_) => false,
    }
}
