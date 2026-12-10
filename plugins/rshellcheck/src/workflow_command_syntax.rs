use actionlint_plugin_sdk::types::{GithubRunEffect, RunScript, Severity};
use actionlint_plugin_sdk::{
    CheckInput, DiagnosticWording, Reporter, Rule, RuleCode, RuleMetadata,
};

use crate::literal_script_output::{LiteralStandardOutput, literal_standard_output};
use crate::run_script_check::{
    UNPARSED_SCRIPT_EXPLANATION, script_file_shell, script_span,
    shell_command_options_stop_the_script_commands,
};
use crate::workflow_commands::{WorkflowCommandLineProblem, WorkflowCommandReader};

pub(crate) struct WorkflowCommandSyntax;

const UNKNOWN_WORKFLOW_COMMAND: RuleCode =
    RuleCode::new("unknown-workflow-command", Severity::Warning)
        .with_effect_on_github_run(GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing);

const WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR: RuleCode = RuleCode::new(
    "workflow-command-without-closing-separator",
    Severity::Warning,
)
.with_effect_on_github_run(GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing);

const HELP: &str = "write ::name::message or ::name key=value::message, and wrap an intended example in ::stop-commands::";

impl Rule for WorkflowCommandSyntax {
    type Subject = actionlint_plugin_sdk::RunScript;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "workflow-command-syntax",
        "Report the lines a bash or sh run script prints with literal commands that start like a workflow command and that the runner prints as text",
        &[
            &UNKNOWN_WORKFLOW_COMMAND,
            &WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR,
        ],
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
        if shell_command_options_stop_the_script_commands(shell_command_options)
            || !script.templates.is_empty()
        {
            return Ok(());
        }
        let lines = match literal_standard_output(&script.text, dialect) {
            Ok(LiteralStandardOutput { lines, .. }) => lines,
            Err(_) => {
                report.unevaluated(script.step, UNPARSED_SCRIPT_EXPLANATION);
                return Ok(());
            }
        };
        let mut reader = WorkflowCommandReader::default();
        let mut reported_ranges = Vec::new();
        for line in lines {
            let Some(problem) = reader.read_line(&line.text) else {
                continue;
            };
            if reported_ranges.contains(&line.byte_range) {
                continue;
            }
            let (code, statement) = match problem {
                WorkflowCommandLineProblem::UnknownCommand { name } => (
                    &UNKNOWN_WORKFLOW_COMMAND,
                    format!(
                        "the runner knows no workflow command \"{name}\", so it prints this line as text"
                    ),
                ),
                WorkflowCommandLineProblem::CommandWithoutClosingSeparator { name } => (
                    &WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR,
                    format!(
                        "workflow command \"{name}\" has no \"::\" after its name and properties, so the runner prints this line as text"
                    ),
                ),
            };
            report.report(
                code,
                script_span(script, line.byte_range.clone()),
                DiagnosticWording::stating(statement).with_help(HELP),
            );
            reported_ranges.push(line.byte_range);
        }
        Ok(())
    }
}
