use actionlint_plugin_sdk::types::{GithubRunEffect, RunScript, Severity};
use actionlint_plugin_sdk::{
    CheckInput, DiagnosticWording, Reporter, Rule, RuleCode, RuleMetadata,
};

use crate::exit_status_parameter_reads_under_errexit::{
    ExitStatusParameterReadsAfterErrexitCommands,
    exit_status_parameter_reads_after_errexit_commands,
};
use crate::run_script_check::{UNPARSED_SCRIPT_EXPLANATION, script_file_shell, script_span};

pub(crate) struct ErrexitStatus;

/// The runner starts `bash` and `sh` with `-e`.
///
/// - [`ScriptHandlerHelpers.cs`, lines 18 and 19][runner-shell-arguments]
///
/// [runner-shell-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L18-L19
const STATUS_READ_AFTER_ERREXIT_COMMAND: RuleCode =
    RuleCode::new("status-read-after-errexit-command", Severity::Warning)
        .with_effect_on_github_run(GithubRunEffect::NoEffectOnTheRun);

impl Rule for ErrexitStatus {
    type Subject = actionlint_plugin_sdk::RunScript;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "errexit-status",
        "Report a read of $? right after a command in a bash or sh run script under errexit, where the shell has already exited on a failure",
        &[&STATUS_READ_AFTER_ERREXIT_COMMAND],
    )
    .reading_script_languages(&["bash", "sh"]);

    fn check(
        &self,
        script: &RunScript,
        _input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        let Some((dialect, shell_command_options)) = script_file_shell(script, report) else {
            return Ok(());
        };
        let reads = match exit_status_parameter_reads_after_errexit_commands(
            &script.text,
            dialect,
            shell_command_options,
        ) {
            Ok(ExitStatusParameterReadsAfterErrexitCommands::Found(reads)) => reads,
            Ok(ExitStatusParameterReadsAfterErrexitCommands::HoldsATemplate) => return Ok(()),
            Err(_) => {
                report.skip(script.step, UNPARSED_SCRIPT_EXPLANATION);
                return Ok(());
            }
        };
        for read in reads {
            report.report(
                &STATUS_READ_AFTER_ERREXIT_COMMAND,
                script_span(script, read),
                DiagnosticWording::stating(
                    "errexit ends the script when the command before this read fails, so \"$?\" reads 0 every time",
                )
                .with_help(
                    "test the command in an if condition, or capture its status with || status=$?",
                ),
            );
        }
        Ok(())
    }
}
