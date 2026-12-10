use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, PinnedSourceLine, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence, RunStep, RunStepView,
};
use actionlint_script_analysis::{
    RunnerFileRecordProblem, RunnerFileWrites, literal_runner_file_writes,
    runner_file_record_problem,
};
use actionlint_semantic_facts::UndeterminedShell;

use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::script_shell::{ScriptShell, UncheckedScriptShell, shell_invocation_of};
use crate::skipped_script_explanation::{UNPARSED_SCRIPT_EXPLANATION, skipped_script_explanation};

pub struct InvalidOutputFile;

const FILE_COMMAND_MANAGER: &str = "src/Runner.Worker/FileCommandManager.cs";

const fn runner_line(line: u32) -> GithubRunEffect {
    GithubRunEffect::StepOrJobFailsWhenReached(RunEffectEvidence::ActionsRunnerSource(
        PinnedSourceLine {
            repository: "actions/runner",
            commit: "34c96b712197f3952e87e3c45135824c8d3b96ab",
            file: FILE_COMMAND_MANAGER,
            line,
        },
    ))
}

pub const LINE_WITHOUT_A_RECORD_FORM: RuleCode = RuleCode {
    name: "line-without-a-record-form",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: runner_line(438),
};

pub const DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER: RuleCode = RuleCode {
    name: "delimited-record-without-name-or-delimiter",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: runner_line(413),
};

pub const DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER: RuleCode = RuleCode {
    name: "delimited-record-without-closing-delimiter",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: runner_line(424),
};

const HELP: &str =
    "write NAME=value, or NAME<<DELIMITER, the value lines and DELIMITER on a line of its own";

impl Rule for InvalidOutputFile {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "invalid-output-file",
        description: "Check the records a bash or sh run script writes with literal commands to GITHUB_OUTPUT, GITHUB_ENV and GITHUB_STATE",
        codes: &[
            &LINE_WITHOUT_A_RECORD_FORM,
            &DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER,
            &DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER,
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
        let files = match literal_runner_file_writes(&script.text, dialect) {
            Ok(RunnerFileWrites::Literal(files)) => files,
            Ok(
                RunnerFileWrites::HoldsATemplate
                | RunnerFileWrites::HoldsAStatementOutsideTheLiteralForms,
            ) => {
                return;
            }
            Err(_) => {
                report.report_skipped_analysis(subject.step.span, UNPARSED_SCRIPT_EXPLANATION);
                return;
            }
        };
        for contents in files {
            let Some(problem) = runner_file_record_problem(&contents.text) else {
                continue;
            };
            let file = contents.file.variable_name();
            let (code, statement) = match problem {
                RunnerFileRecordProblem::LineIsNeitherForm { line } => (
                    &LINE_WITHOUT_A_RECORD_FORM,
                    format!(
                        "{file} receives the line \"{line}\", which is neither NAME=value nor NAME<<DELIMITER"
                    ),
                ),
                RunnerFileRecordProblem::DelimitedRecordWithEmptyNameOrDelimiter { line } => (
                    &DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER,
                    format!(
                        "{file} receives the record \"{line}\", which lacks a name or a delimiter"
                    ),
                ),
                RunnerFileRecordProblem::DelimitedRecordWithoutItsDelimiter { name, delimiter } => {
                    (
                        &DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER,
                        format!(
                            "{file} receives the record \"{name}<<{delimiter}\" and no line \"{delimiter}\" that ends it"
                        ),
                    )
                }
            };
            report.report(
                code,
                source_span_of_run_script_bytes(
                    subject.step,
                    subject.run,
                    script,
                    contents.destination_byte_range,
                ),
                DiagnosticWording::stating(statement).with_help(HELP),
            );
        }
    }
}
