use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, PinnedSourceLine, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence, RunStep, RunStepView,
};
use actionlint_script_analysis::{
    LiteralStandardOutput, WorkflowCommandLineProblem, WorkflowCommandReader,
    literal_standard_output,
};
use actionlint_semantic_facts::UndeterminedShell;

use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::script_shell::{ScriptShell, UncheckedScriptShell, shell_invocation_of};
use crate::skipped_script_explanation::{UNPARSED_SCRIPT_EXPLANATION, skipped_script_explanation};

pub struct WorkflowCommandSyntax;

const fn action_command_line(line: u32) -> GithubRunEffect {
    GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing(
        RunEffectEvidence::ActionsRunnerSource(PinnedSourceLine {
            repository: "actions/runner",
            commit: "34c96b712197f3952e87e3c45135824c8d3b96ab",
            file: "src/Runner.Common/ActionCommand.cs",
            line,
        }),
    )
}

pub const UNKNOWN_WORKFLOW_COMMAND: RuleCode = RuleCode {
    name: "unknown-workflow-command",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: action_command_line(86),
};

pub const WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR: RuleCode = RuleCode {
    name: "workflow-command-without-closing-separator",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: action_command_line(70),
};

const HELP: &str = "write ::name::message or ::name key=value::message, and wrap an intended example in ::stop-commands::";

impl Rule for WorkflowCommandSyntax {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: crate::WORKFLOW_COMMAND_SYNTAX_RULE_ID,
        description: "Report the lines a bash or sh run script prints with literal commands that start like a workflow command and that the runner prints as text",
        codes: &[
            &UNKNOWN_WORKFLOW_COMMAND,
            &WORKFLOW_COMMAND_WITHOUT_CLOSING_SEPARATOR,
        ],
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
        let dialect = match shell_invocation_of(context.inherited()) {
            ScriptShell::ReadsRunBlockAsScriptFile { dialect, .. } => dialect,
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
        let lines = match literal_standard_output(&script.text, dialect) {
            Ok(LiteralStandardOutput::Lines { lines, .. }) => lines,
            Ok(LiteralStandardOutput::HoldsATemplate) => return,
            Err(_) => {
                report.report_skipped_analysis(subject.step.span, UNPARSED_SCRIPT_EXPLANATION);
                return;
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
