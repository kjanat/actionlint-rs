use actionlint_rule_api::{Reporter, RunStepView};
use actionlint_run_script_reading::{
    ScriptReaderLanguage, ScriptReading, UNCLOSED_OPENING_BRACE_LIMIT, UnlistedEnvironmentReadForm,
    read_script,
};
use actionlint_workflow_model::TextWithSourceMap;

use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::script_shell::ScriptReaderChoice;

/// Reads the run script with the reader of its language. A script in a language without a
/// reader, and a Python, JavaScript or Rust script that fails to parse, is a place the rule leaves
/// unevaluated. The rshellcheck plugin reports the syntax errors of a bash or sh script.
pub(crate) fn read_run_script_or_report_the_unevaluated_place(
    subject: &RunStepView<'_>,
    script: &TextWithSourceMap,
    choice: ScriptReaderChoice,
    report: &mut Reporter,
) -> Option<ScriptReading> {
    let language = match choice {
        ScriptReaderChoice::ReadsTheScriptAs(language) => language,
        ScriptReaderChoice::LanguageWithoutReader { language, .. } => {
            report.report_unevaluated_place(
                source_span_of_run_script_bytes(
                    subject.step,
                    subject.run,
                    script,
                    0..script.text.len(),
                ),
                format!("cannot check a run script in {language}, a language without a reader"),
            );
            return None;
        }
        ScriptReaderChoice::ShellStopsBeforeTheScript | ScriptReaderChoice::Unread(_) => {
            return None;
        }
    };
    let reading = read_script(&script.text, language);
    let shell_script = matches!(language, ScriptReaderLanguage::PosixShell(_));
    let unreadable = reading
        .unlisted_environment_reads
        .iter()
        .find_map(|read| match &read.form {
            UnlistedEnvironmentReadForm::ScriptFailsToParse { message } => Some((
                (!shell_script).then(|| {
                    format!("cannot check a run script that fails to parse: {message}")
                }),
                read.byte_range.clone(),
            )),
            UnlistedEnvironmentReadForm::UnclosedOpeningBracesPastTheReadingLimit => Some((
                Some(format!(
                    "cannot check a run script that leaves more than {UNCLOSED_OPENING_BRACE_LIMIT} opening braces unclosed"
                )),
                read.byte_range.clone(),
            )),
            UnlistedEnvironmentReadForm::ComputedName
            | UnlistedEnvironmentReadForm::WholeEnvironment
            | UnlistedEnvironmentReadForm::NamesWithPrefix(_)
            | UnlistedEnvironmentReadForm::EvaluatedCode
            | UnlistedEnvironmentReadForm::IndirectExpansion
            | UnlistedEnvironmentReadForm::EnvironmentListingCommand
            | UnlistedEnvironmentReadForm::UnsetOfAComputedName
            | UnlistedEnvironmentReadForm::AssignmentToAComputedName(_)
            | UnlistedEnvironmentReadForm::NestingDeeperThanTheReaderFollows => None,
        });
    if let Some((explanation, byte_range)) = unreadable {
        if let Some(explanation) = explanation {
            let byte_range = if byte_range.is_empty() {
                0..script.text.len()
            } else {
                byte_range
            };
            report.report_unevaluated_place(
                source_span_of_run_script_bytes(subject.step, subject.run, script, byte_range),
                explanation,
            );
        }
        return None;
    }
    Some(reading)
}
