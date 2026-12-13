use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const GO: ScriptReaderLanguage = ScriptReaderLanguage::Go;

#[test]
fn a_go_program_reads_variables_prints_and_appends_to_the_output_file() {
    let script = indoc! {r#"
        package main

        import (
            "fmt"
            "os"
        )

        func main() {
            version := os.Getenv("VERSION")
            os.Setenv("MODE", "release")
            fmt.Println("::notice::Built", "now")
            fmt.Printf("version=%s\n", version)
            output, err := os.OpenFile(os.Getenv("GITHUB_OUTPUT"), os.O_APPEND|os.O_WRONLY, 0644)
            if err != nil {
                panic(err)
            }
            fmt.Fprintln(output, "ready=true")
            output.WriteString("count=1\n")
        }
    "#};
    let reading = read(script, GO);
    let mut variables = reads(&["VERSION"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built now\n", "\"::notice::Built\""),
                (None, "\"version=%s\\n\""),
            ],
            vec![
                appended(RunnerFile::Output, "ready=true\n", "output"),
                appended(RunnerFile::Output, "count=1\n", "output"),
            ]
        )
    );
}

#[test]
fn a_go_file_created_on_a_path_variable_starts_empty() {
    let script = indoc! {r##"
        summary := os.Getenv("GITHUB_STEP_SUMMARY")
        file, _ := os.Create(summary)
        file.WriteString("# Report\n")
    "##};
    similar_asserts::assert_eq!(
        actual: read(script, GO).runner_files,
        expected: vec![
            (
                RunnerFile::StepSummary,
                RunnerFileWriteMode::Truncate,
                Some(String::new()),
                "Create"
            ),
            appended(RunnerFile::StepSummary, "# Report\n", "file"),
        ]
    );
}

#[test]
fn computed_names_and_the_whole_environment_are_unlisted_reads() {
    let script = indoc! {r#"
        value := os.Getenv(name)
        for _, entry := range os.Environ() {}
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, GO).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::ComputedName, "name"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "os.Environ"),
        ]
    );
}

#[test]
fn a_reassignment_ends_the_handle_and_an_open_without_append_or_truncation_writes_unknown_text() {
    let script = indoc! {r#"
        f, _ := os.Create(os.Getenv("GITHUB_OUTPUT"))
        f, _ = os.Create("other.txt")
        fmt.Fprintln(f, "bad")
        g, _ := os.OpenFile(os.Getenv("GITHUB_ENV"), os.O_WRONLY, 0644)
        g.WriteString("A=1\n")
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, GO).runner_files,
        expected: vec![
            (RunnerFile::Output, RunnerFileWriteMode::Truncate, Some(String::new()), "Create"),
            (RunnerFile::Environment, RunnerFileWriteMode::Append, None, "OpenFile"),
            appended(RunnerFile::Environment, "A=1\n", "g"),
        ]
    );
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
        package main

        import (
            "fmt"
            "os"
        )

        func main() {
            output, _ := os.OpenFile(os.Getenv("GITHUB_OUTPUT"), os.O_APPEND|os.O_WRONLY, 0644)
            fmt.Fprintln(output, "ran=1")
            if len(os.Args) > 1 {
                fmt.Fprintln(output, "debug")
            }
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, GO).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "output"),
            unknown("output"),
        ]
    );
}

#[test]
fn an_unmodelled_call_on_a_runner_file_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        package main

        import (
            "io"
            "os"
        )

        func main() {
            output, _ := os.OpenFile(os.Getenv("GITHUB_OUTPUT"), os.O_APPEND|os.O_WRONLY, 0644)
            output.WriteString("a=1\n")
            io.WriteString(output, "b=1\n")
            output.Write([]byte("c=1\n"))
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, GO).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "output"),
            unknown("WriteString"),
            unknown("Write"),
        ]
    );
}

#[test]
fn a_character_literal_with_a_quote_leaves_the_code_after_it_read() {
    let script = indoc! {r#"
        package main

        import (
            "fmt"
            "os"
        )

        func main() {
            quote := '"'
            escaped := '\''
            fmt.Println(quote, escaped, os.Getenv("HEAD_REF"))
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, GO).variables,
        expected: reads(&["HEAD_REF"])
    );
}
