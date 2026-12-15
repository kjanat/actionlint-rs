use actionlint_plugin_sdk::types::{GithubRunEffect, RunScript, Severity};
use actionlint_plugin_sdk::{
    CheckInput, DiagnosticWording, Reporter, Rule, RuleCode, RuleMetadata,
};

use crate::run_script_check::{
    UNPARSED_SCRIPT_EXPLANATION, script_file_shell, script_span,
    shell_command_options_stop_the_script_commands,
};
use crate::runner_file_writes::{
    RunnerFileRecordProblem, RunnerFileWrites, literal_runner_file_writes,
    runner_file_record_problem,
};

pub(crate) struct InvalidOutputFile;

const LINE_WITHOUT_A_RECORD_FORM: RuleCode =
    RuleCode::new("line-without-a-record-form", Severity::Error)
        .with_effect_on_github_run(GithubRunEffect::StepOrJobFailsWhenReached);

const DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER: RuleCode = RuleCode::new(
    "delimited-record-without-name-or-delimiter",
    Severity::Error,
)
.with_effect_on_github_run(GithubRunEffect::StepOrJobFailsWhenReached);

const DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER: RuleCode = RuleCode::new(
    "delimited-record-without-closing-delimiter",
    Severity::Error,
)
.with_effect_on_github_run(GithubRunEffect::StepOrJobFailsWhenReached);

const HELP: &str =
    "write NAME=value, or NAME<<DELIMITER, the value lines and DELIMITER on a line of its own";

impl Rule for InvalidOutputFile {
    type Subject = actionlint_plugin_sdk::RunScript;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "invalid-output-file",
        "Check the records a bash or sh run script writes with literal commands to GITHUB_OUTPUT, GITHUB_ENV and GITHUB_STATE",
        &[
            &LINE_WITHOUT_A_RECORD_FORM,
            &DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER,
            &DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER,
        ],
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
        if shell_command_options_stop_the_script_commands(shell_command_options)
            || !script.templates.is_empty()
        {
            return Ok(());
        }
        let files = match literal_runner_file_writes(&script.text, dialect) {
            Ok(RunnerFileWrites::Literal(files)) => files,
            Ok(RunnerFileWrites::HoldsAStatementOutsideTheLiteralForms) => return Ok(()),
            Err(_) => {
                report.unevaluated(script.step, UNPARSED_SCRIPT_EXPLANATION);
                return Ok(());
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
                script_span(script, contents.destination_byte_range),
                DiagnosticWording::stating(statement).with_help(HELP),
            );
        }
        Ok(())
    }
}
