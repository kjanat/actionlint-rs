use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::DistinctValues;
use actionlint_diagnostic::Severity;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::RunStep;
use actionlint_rule_analysis::subjects::RunStepView;
use actionlint_run_script_reading::literal_standard_output_lines;
use actionlint_run_script_reading::script_reader_choice;

use crate::run_script_reading_or_unevaluated_place::read_run_script_or_report_the_unevaluated_place;
use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::script_shell::shell_command_options_stop_the_script_commands;
use crate::workflow_command_lines::WorkflowCommandLineProblem;
use crate::workflow_command_lines::WorkflowCommandReader;

pub struct WorkflowCommandSyntax {
    pub custom_shells: CustomShells,
}

pub const UNKNOWN_WORKFLOW_COMMAND: RuleCode =
    RuleCode::new("unknown-workflow-command", Severity::Warning);

pub const WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR: RuleCode = RuleCode::new(
    "workflow-command-without-closing-separator",
    Severity::Warning,
);

const HELP: &str = "::stop-commands:: turns off commands for lines you want to print";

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
            let mut reported_ranges = DistinctValues::default();
            for line in literal_standard_output_lines(&reading.standard_output) {
                let Some(problem) = reader.read_line(&line.text) else {
                    continue;
                };
                if !reported_ranges.add(line.byte_range.clone()) {
                    continue;
                }
                let (code, statement) = match problem {
                    WorkflowCommandLineProblem::UnknownCommand { name } => (
                        &UNKNOWN_WORKFLOW_COMMAND,
                        format!(
                            "workflow command \"{name}\" doesn't exist, so this line is only printed"
                        ),
                    ),
                    WorkflowCommandLineProblem::CommandWithoutClosingSeparator { name } => (
                        &WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR,
                        format!(
                            "workflow command \"{name}\" has no closing \"::\", so this line is only printed"
                        ),
                    ),
                };
                report.report(
                    code,
                    source_span_of_run_script_bytes(
                        subject.step,
                        subject.run,
                        script,
                        line.byte_range,
                    ),
                    DiagnosticWording::stating(statement).with_help(HELP),
                );
            }
        }
    }
}
