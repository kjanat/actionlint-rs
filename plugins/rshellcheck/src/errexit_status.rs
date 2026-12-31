use actionlint_sdk::CheckInput;
use actionlint_sdk::DiagnosticWording;
use actionlint_sdk::Reporter;
use actionlint_sdk::Rule;
use actionlint_sdk::RuleCode;
use actionlint_sdk::RuleMetadata;
use actionlint_sdk::types::RunScript;
use actionlint_sdk::types::Severity;

use crate::run_script_check::script_file_shell;
use crate::run_script_check::script_span;

pub(crate) struct ErrexitStatus;

/// The runner starts `bash` and `sh` with `-e`.
///
/// - [`ScriptHandlerHelpers.cs`, lines 18 and 19][runner-shell-arguments]
///
/// [runner-shell-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L18-L19
const SCRIPT_READS_STATUS_AFTER_ERREXIT_COMMAND: RuleCode =
    RuleCode::new("status-read-after-errexit-command", Severity::Warning);

impl Rule for ErrexitStatus {
    type Subject = actionlint_sdk::RunScript;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "errexit-status",
        "Report a read of $? right after a command in a bash or sh run script under errexit, where the shell has already exited on a failure",
        &[&SCRIPT_READS_STATUS_AFTER_ERREXIT_COMMAND],
    )
    .reading_script_languages(&["bash", "sh"])
    .disabled_by_default();

    fn check(
        &self,
        script: &RunScript,
        _input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        let Some(_) = script_file_shell(script, report) else {
            return Ok(());
        };
        if !script.templates.is_empty() {
            return Ok(());
        }
        let Some(reads) = &script.shell.successful_status_reads else {
            report.unevaluated(
                script.step.span,
                "cannot determine the shell exit status in this script".to_owned(),
            );
            return Ok(());
        };
        for read in reads {
            report.report(
                &SCRIPT_READS_STATUS_AFTER_ERREXIT_COMMAND,
                script_span(script,read.start as usize..read.end as usize),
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
