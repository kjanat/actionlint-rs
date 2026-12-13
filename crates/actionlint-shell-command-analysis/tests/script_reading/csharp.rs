use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const CSHARP: ScriptReaderLanguage = ScriptReaderLanguage::CSharp;

#[test]
fn a_csharp_script_reads_variables_prints_and_appends_to_the_output_file() {
    let script = indoc! {r##"
        var version = Environment.GetEnvironmentVariable("VERSION");
        Environment.SetEnvironmentVariable("MODE", "release");
        Console.WriteLine("::notice::Built");
        Console.WriteLine($"version={version}");
        File.AppendAllText(Environment.GetEnvironmentVariable("GITHUB_OUTPUT"), "ready=true\n");
        var summary = Environment.GetEnvironmentVariable("GITHUB_STEP_SUMMARY");
        using var writer = File.AppendText(summary);
        writer.WriteLine("# Report");
    "##};
    let reading = read(script, CSHARP);
    let mut variables = reads(&["VERSION"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built\n", "\"::notice::Built\""),
                (None, "$\"version={version}\""),
            ],
            vec![
                appended(
                    RunnerFile::Output,
                    "ready=true\n",
                    "Environment.GetEnvironmentVariable(\"GITHUB_OUTPUT\")"
                ),
                appended(RunnerFile::StepSummary, "# Report\n", "writer"),
            ]
        )
    );
}

#[test]
fn computed_names_and_the_whole_environment_are_unlisted_reads() {
    let script = indoc! {r#"
        var value = Environment.GetEnvironmentVariable(name);
        var all = Environment.GetEnvironmentVariables();
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, CSHARP).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::ComputedName, "name"),
            (
                UnlistedEnvironmentReadForm::WholeEnvironment,
                "Environment.GetEnvironmentVariables"
            ),
        ]
    );
}

#[test]
fn an_interpolated_string_reads_the_variables_of_its_expressions() {
    let script = "Console.WriteLine($\"{Environment.GetEnvironmentVariable(\"HEAD_REF\")}\");\n";
    similar_asserts::assert_eq!(actual: read(script, CSHARP).variables, expected: reads(&["HEAD_REF"]));
}

#[test]
fn a_reassignment_to_another_path_ends_the_runner_file_binding() {
    let script = indoc! {r#"
        var p = Environment.GetEnvironmentVariable("GITHUB_OUTPUT");
        p = "other.txt";
        File.AppendAllText(p, "bad\n");
    "#};
    similar_asserts::assert_eq!(actual: read(script, CSHARP).runner_files, expected: vec![]);
}

#[test]
fn a_write_inside_a_condition_function_or_loop_has_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        var path = Environment.GetEnvironmentVariable("GITHUB_OUTPUT");
        File.AppendAllText(path, "ran=1\n");
        if (args.Length > 0)
        {
            File.AppendAllText(path, "debug\n");
        }
        if (args.Length > 1) File.AppendAllText(path, "maybe\n");
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, CSHARP).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "path"),
            unknown("path"),
            unknown("path"),
        ]
    );
}

#[test]
fn an_extra_argument_or_an_unmodelled_call_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        var path = Environment.GetEnvironmentVariable("GITHUB_OUTPUT");
        File.AppendAllText(path, "a=1\n");
        File.AppendAllText(path, "b=1\n", Encoding.Unicode);
        File.AppendAllLines(path, new[] { "c=1" });
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, CSHARP).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "path"),
            unknown("path"),
            unknown("AppendAllLines"),
        ]
    );
}

#[test]
fn a_character_literal_with_a_quote_leaves_the_code_after_it_read() {
    let script = indoc! {r#"
        char quote = '"';
        char escaped = '\'';
        Console.WriteLine(Environment.GetEnvironmentVariable("HEAD_REF"));
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, CSHARP).variables,
        expected: reads(&["HEAD_REF"])
    );
}
