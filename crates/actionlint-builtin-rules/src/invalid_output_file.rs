use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunStep, RunStepView,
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

pub const LINE_WITHOUT_A_RECORD_FORM: RuleCode = RuleCode::new(
    "line-without-a-record-form",
    Severity::Error,
    GithubRunEffect::StepOrJobFailsWhenReached,
);

pub const DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER: RuleCode = RuleCode::new(
    "delimited-record-without-name-or-delimiter",
    Severity::Error,
    GithubRunEffect::StepOrJobFailsWhenReached,
);

pub const DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER: RuleCode = RuleCode::new(
    "delimited-record-without-closing-delimiter",
    Severity::Error,
    GithubRunEffect::StepOrJobFailsWhenReached,
);

const HELP: &str =
    "write NAME=value, or NAME<<DELIMITER, the value lines and DELIMITER on a line of its own";

impl Rule for InvalidOutputFile {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "invalid-output-file",
        "Check the records a bash or sh run script writes with literal commands to GITHUB_OUTPUT, GITHUB_ENV and GITHUB_STATE",
        &[
            &LINE_WITHOUT_A_RECORD_FORM,
            &DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER,
            &DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER,
        ],
    );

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
