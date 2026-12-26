use actionlint_plugin_sdk::CheckInput;
use actionlint_plugin_sdk::DiagnosticWording;
use actionlint_plugin_sdk::Reporter;
use actionlint_plugin_sdk::Rule;
use actionlint_plugin_sdk::RuleCode;
use actionlint_plugin_sdk::RuleMetadata;
use actionlint_plugin_sdk::types::RunScript;
use actionlint_plugin_sdk::types::Severity;

use crate::exit_status_parameter_reads_under_errexit::exit_status_parameter_reads_after_errexit_commands;
use crate::run_script_check::script_file_shell;
use crate::run_script_check::script_span;
use crate::run_script_check::unparsed_script_explanation;

pub(crate) struct ErrexitStatus;

/// The runner starts `bash` and `sh` with `-e`.
///
/// - [`ScriptHandlerHelpers.cs`, lines 18 and 19][runner-shell-arguments]
///
/// [runner-shell-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L18-L19
const STATUS_READ_AFTER_ERREXIT_COMMAND: RuleCode =
    RuleCode::new("status-read-after-errexit-command", Severity::Warning);

impl Rule for ErrexitStatus {
    type Subject = actionlint_plugin_sdk::RunScript;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "errexit-status",
        "Report a read of $? right after a command in a bash or sh run script under errexit, where the shell has already exited on a failure",
        &[&STATUS_READ_AFTER_ERREXIT_COMMAND],
    )
    .reading_script_languages(&["bash", "sh"])
    .disabled_until_the_configuration_enables_it();

    fn check(
        &self,
        script: &RunScript,
        _input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        let Some((dialect, shell_command_options)) = script_file_shell(script, report) else {
            return Ok(());
        };
        if !script.templates.is_empty() {
            return Ok(());
        }
        let reads = match exit_status_parameter_reads_after_errexit_commands(
            &script.text,
            dialect,
            shell_command_options,
        ) {
            Ok(reads) => reads,
            Err(failure) => {
                report.unevaluated(script.step, unparsed_script_explanation(&failure));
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
