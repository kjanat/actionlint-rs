use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunStep, RunStepView,
};
use actionlint_script_analysis::{
    StatusReadsAfterErrexitCommands, status_reads_after_errexit_commands,
};
use actionlint_semantic_facts::UndeterminedShell;

use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::script_shell::{ScriptShell, UncheckedScriptShell, shell_invocation_of};
use crate::skipped_script_explanation::{UNPARSED_SCRIPT_EXPLANATION, skipped_script_explanation};

pub struct ErrexitStatus;

/// The runner starts `bash` and `sh` with `-e`.
///
/// - [`ScriptHandlerHelpers.cs`, lines 18 and 19][runner-shell-arguments]
///
/// [runner-shell-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L18-L19
pub const STATUS_READ_AFTER_ERREXIT_COMMAND: RuleCode = RuleCode {
    name: "status-read-after-errexit-command",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ErrexitStatus {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: crate::ERREXIT_STATUS_RULE_ID,
        description: "Report a read of $? right after a command in a bash or sh run script under errexit, where the shell has already exited on a failure",
        codes: &[&STATUS_READ_AFTER_ERREXIT_COMMAND],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &RunStepView<'project>,
        context: &RuleContext<'project, RunStep>,
        report: &mut Reporter,
    ) {
        let Some(script) = &subject.run.script_text else {
            return;
        };
        let (dialect, startup) = match shell_invocation_of(context.inherited()) {
            ScriptShell::ReadsRunBlockAsScriptFile { dialect, startup } => (dialect, startup),
            ScriptShell::StopsBeforeTheScript
            | ScriptShell::Unchecked(UncheckedScriptShell::Undetermined(
                UndeterminedShell::CompositeStepWithoutShell,
            )) => return,
            ScriptShell::Unchecked(unchecked) => {
                report.report_skipped_analysis(
                    subject.step.span,
                    skipped_script_explanation(&unchecked),
                );
                return;
            }
        };
        let reads = match status_reads_after_errexit_commands(&script.text, dialect, &startup) {
            Ok(StatusReadsAfterErrexitCommands::Found(reads)) => reads,
            Ok(StatusReadsAfterErrexitCommands::HoldsATemplate) => return,
            Err(_) => {
                report.report_skipped_analysis(subject.step.span, UNPARSED_SCRIPT_EXPLANATION);
                return;
            }
        };
        for read in reads {
            report.report(
                &STATUS_READ_AFTER_ERREXIT_COMMAND,
                source_span_of_run_script_bytes(subject.step, subject.run, script, read),
                DiagnosticWording::stating(
                    "errexit ends the script when the command before this read fails, so \"$?\" reads 0 every time",
                )
                .with_help(
                    "test the command in an if condition, or capture its status with || status=$?",
                ),
            );
        }
    }
}
