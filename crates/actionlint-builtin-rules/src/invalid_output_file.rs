use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::RunStep;
use actionlint_rule_analysis::subjects::RunStepView;
use actionlint_run_script_reading::RunnerFile;
use actionlint_run_script_reading::literal_runner_file_contents;
use actionlint_run_script_reading::script_reader_choice;
use actionlint_workflow_documents::model_queries::RunnerPlatform;

use crate::run_script_reading_or_unevaluated_place::read_run_script_or_report_the_unevaluated_place;
use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::runner_file_records::RunnerFileLineEnds;
use crate::runner_file_records::RunnerFileRecordProblem;
use crate::runner_file_records::runner_file_record_problem;
use crate::script_shell::shell_command_options_stop_the_script_commands;

pub struct InvalidOutputFile {
    pub custom_shells: CustomShells,
}

pub const LINE_WITHOUT_A_RECORD_FORM: RuleCode =
    RuleCode::new("line-without-a-record-form", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER: RuleCode = RuleCode::new(
    "delimited-record-without-name-or-delimiter",
    Severity::Error,
)
.rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER: RuleCode = RuleCode::new(
    "delimited-record-without-closing-delimiter",
    Severity::Error,
)
.rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

const HELP: &str =
    "a value of several lines is NAME<<DELIMITER, the lines, and DELIMITER on its own line";

const RECORD_FILES: [RunnerFile; 3] = [
    RunnerFile::Output,
    RunnerFile::Environment,
    RunnerFile::State,
];

impl Rule for InvalidOutputFile {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "invalid-output-file",
        "Check the records a run script writes as literal text to GITHUB_OUTPUT, GITHUB_ENV and GITHUB_STATE",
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
        let settings = context.inherited();
        let line_ends = match settings.runner.platform {
            RunnerPlatform::MacOsOrLinux => RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner,
            RunnerPlatform::Windows => {
                RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner
            }
            RunnerPlatform::Undetermined(_) => RunnerFileLineEnds::EitherRunner,
        };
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
            for contents in literal_runner_file_contents(&reading.runner_file_writes) {
                if !RECORD_FILES.contains(&contents.file) {
                    continue;
                }
                let Some(problem) = runner_file_record_problem(&contents.text, line_ends) else {
                    continue;
                };
                let file = contents.file.variable_name();
                let (code, statement) = match problem {
                    RunnerFileRecordProblem::LineIsNeitherForm { line } => (
                        &LINE_WITHOUT_A_RECORD_FORM,
                        format!("{file} gets the line \"{line}\", which isn't NAME=value"),
                    ),
                    RunnerFileRecordProblem::DelimitedRecordWithEmptyNameOrDelimiter { line } => (
                        &DELIMITED_RECORD_WITHOUT_NAME_OR_DELIMITER,
                        format!("{file} gets \"{line}\", which has no name or delimiter"),
                    ),
                    RunnerFileRecordProblem::DelimitedRecordWithoutItsDelimiter {
                        name,
                        delimiter,
                    } => (
                        &DELIMITED_RECORD_WITHOUT_CLOSING_DELIMITER,
                        format!(
                            "{file} receives the record \"{name}<<{delimiter}\" and no line \"{delimiter}\" that ends it"
                        ),
                    ),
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
}
