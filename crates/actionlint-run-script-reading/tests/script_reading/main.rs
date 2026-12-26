mod javascript;
mod literal_text;
mod posix_shell;
mod python;
mod rust_language;

use actionlint_run_script_reading::EnvironmentVariableAccess;
use actionlint_run_script_reading::RunnerFile;
use actionlint_run_script_reading::RunnerFileWriteMode;
use actionlint_run_script_reading::ScriptReaderLanguage;
use actionlint_run_script_reading::ScriptReading;
use actionlint_run_script_reading::UnlistedEnvironmentReadForm;
use actionlint_run_script_reading::WrittenText;
use actionlint_run_script_reading::read_script;

#[derive(Debug, PartialEq, Eq)]
struct ReadingTexts<'script> {
    variables: Vec<(EnvironmentVariableAccess, &'script str)>,
    unlisted: Vec<(UnlistedEnvironmentReadForm, &'script str)>,
    printed: Vec<(Option<String>, &'script str)>,
    runner_files: Vec<(
        RunnerFile,
        RunnerFileWriteMode,
        Option<String>,
        &'script str,
    )>,
}

fn literal(text: &WrittenText) -> Option<String> {
    match text {
        WrittenText::Literal(text) => Some(text.clone()),
        WrittenText::Unknown => None,
    }
}

fn texts_of<'script>(script: &'script str, reading: &ScriptReading) -> ReadingTexts<'script> {
    ReadingTexts {
        variables: reading
            .environment_variables
            .iter()
            .map(|mention| (mention.access, &script[mention.name_byte_range.clone()]))
            .collect(),
        unlisted: reading
            .unlisted_environment_reads
            .iter()
            .map(|read| (read.form.clone(), &script[read.byte_range.clone()]))
            .collect(),
        printed: reading
            .standard_output
            .iter()
            .map(|write| (literal(&write.text), &script[write.byte_range.clone()]))
            .collect(),
        runner_files: reading
            .runner_file_writes
            .iter()
            .map(|write| {
                (
                    write.file,
                    write.mode,
                    literal(&write.text),
                    &script[write.destination_byte_range.clone()],
                )
            })
            .collect(),
    }
}

fn read(script: &str, language: ScriptReaderLanguage) -> ReadingTexts<'_> {
    texts_of(script, &read_script(script, language))
}

fn reads(names: &[&'static str]) -> Vec<(EnvironmentVariableAccess, &'static str)> {
    names
        .iter()
        .map(|name| (EnvironmentVariableAccess::Read, *name))
        .collect()
}

fn printed(text: &str, source: &'static str) -> (Option<String>, &'static str) {
    (Some(text.to_owned()), source)
}

fn appended(
    file: RunnerFile,
    text: &str,
    destination: &'static str,
) -> (
    RunnerFile,
    RunnerFileWriteMode,
    Option<String>,
    &'static str,
) {
    (
        file,
        RunnerFileWriteMode::Append,
        Some(text.to_owned()),
        destination,
    )
}
