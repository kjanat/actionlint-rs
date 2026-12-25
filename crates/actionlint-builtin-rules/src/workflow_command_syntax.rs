use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_project_model::step_shells::CustomShells;
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::{RunStep, RunStepView};
use actionlint_run_script_reading::{literal_standard_output_lines, script_reader_choice};

use crate::run_script_reading_or_unevaluated_place::read_run_script_or_report_the_unevaluated_place;
use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::script_shell::shell_command_options_stop_the_script_commands;
use crate::workflow_command_lines::{WorkflowCommandLineProblem, WorkflowCommandReader};

pub struct WorkflowCommandSyntax {
    pub custom_shells: CustomShells,
}

pub const UNKNOWN_WORKFLOW_COMMAND: RuleCode =
    RuleCode::new("unknown-workflow-command", Severity::Warning);

pub const WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR: RuleCode = RuleCode::new(
    "workflow-command-without-closing-separator",
    Severity::Warning,
);

const HELP: &str = "write ::name::message or ::name key=value::message, and wrap an intended example in ::stop-commands::";

impl Rule for WorkflowCommandSyntax {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "workflow-command-syntax",
        "Report the literal lines a run script prints that start like a workflow command and that the runner prints as text",
        &[
            &UNKNOWN_WORKFLOW_COMMAND,
            &WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR,
        ],
    )
    .disabled_until_the_configuration_enables_it();

    fn check<'project>(
        &self,
        subject: &RunStepView<'project>,
        context: &RuleContext<'project, RunStep>,
        report: &mut Reporter,
    ) {
        let Some(script) = &subject.run.script_text else {
            return;
        };
        let settings = context.inherited();
        for shell in &settings.possible_shells {
            if shell_command_options_stop_the_script_commands(shell) {
                continue;
            }
            let choice = script_reader_choice(shell, &self.custom_shells);
            let Some(reading) =
                read_run_script_or_report_the_unevaluated_place(subject, script, choice, report)
            else {
                continue;
            };
            let mut reader = WorkflowCommandReader::default();
            let mut reported_ranges = Vec::new();
            for line in literal_standard_output_lines(&reading.standard_output) {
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
                    source_span_of_run_script_bytes(
                        subject.step,
                        subject.run,
                        script,
                        line.byte_range.clone(),
                    ),
                    DiagnosticWording::stating(statement).with_help(HELP),
                );
                reported_ranges.push(line.byte_range);
            }
        }
    }
}
