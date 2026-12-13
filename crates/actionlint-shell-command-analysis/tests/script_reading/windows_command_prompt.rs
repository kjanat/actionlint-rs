use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const CMD: ScriptReaderLanguage = ScriptReaderLanguage::WindowsCommandPrompt;

#[test]
fn a_cmd_script_reads_variables_echoes_and_appends_to_the_output_file() {
    let script = indoc! {r#"
        @echo off
        rem build %SKIPPED%
        set "MODE=release"
        echo ::notice::Built
        echo version=%VERSION%
        echo ready=true>>"%GITHUB_OUTPUT%"
        echo.
        set
    "#};
    let reading = read(script, CMD);
    similar_asserts::assert_eq!(
        actual: reading.variables,
        expected: vec![
            (EnvironmentVariableAccess::Set, "MODE"),
            (EnvironmentVariableAccess::Read, "VERSION"),
            (EnvironmentVariableAccess::Read, "GITHUB_OUTPUT"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files, reading.unlisted),
        expected: (
            vec![
                printed("::notice::Built\r\n", "::notice::Built"),
                (None, "version=%VERSION%"),
                printed("\r\n", ""),
            ],
            vec![appended(
                RunnerFile::Output,
                "ready=true\r\n",
                "\"%GITHUB_OUTPUT%\""
            )],
            vec![(UnlistedEnvironmentReadForm::EnvironmentListingCommand, "set")]
        )
    );
}

#[test]
fn echo_without_a_separator_quoted_redirection_signs_and_templates_print_as_cmd_prints() {
    let script = indoc! {r#"
        echoé
        echo ::bogus:: "a>b"
        echo ${{ inputs.message }} done
        echo x^>y
        echo plain
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, CMD).printed,
        expected: vec![
            printed("::bogus:: \"a>b\"\r\n", "::bogus:: \"a>b\""),
            (None, "${{ inputs.message }} done"),
            (None, "x^>y"),
            printed("plain\r\n", "plain"),
        ]
    );
}

#[test]
fn a_runner_file_name_matches_without_case() {
    let script = "echo bad>>\"%github_output%\"\n";
    similar_asserts::assert_eq!(
        actual: read(script, CMD).runner_files,
        expected: vec![appended(RunnerFile::Output, "bad\r\n", "\"%github_output%\"")]
    );
}

#[test]
fn an_arithmetic_set_reads_every_name_it_does_not_assign() {
    let script = "set /a TOTAL=OLD+1, COUNT+=0x10\n";
    similar_asserts::assert_eq!(
        actual: read(script, CMD).variables,
        expected: vec![
            (EnvironmentVariableAccess::Set, "TOTAL"),
            (EnvironmentVariableAccess::Read, "OLD"),
            (EnvironmentVariableAccess::Set, "COUNT"),
        ]
    );
}

#[test]
fn a_substring_or_replacement_expansion_reads_its_variable() {
    similar_asserts::assert_eq!(
        actual: read("echo %HEAD_REF:~0,4% %BASE_REF:main=trunk%\n", CMD).variables,
        expected: reads(&["HEAD_REF", "BASE_REF"])
    );
}

#[test]
fn a_write_under_a_condition_in_a_block_or_after_exit_has_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        echo ran=yes>>"%GITHUB_OUTPUT%"
        if exist build echo built=yes>>"%GITHUB_OUTPUT%"
        if defined DEBUG (
          echo debug=yes>>"%GITHUB_OUTPUT%"
        )
        dir build && echo listed=yes>>"%GITHUB_OUTPUT%"
        exit /b 0
        echo after=yes>>"%GITHUB_OUTPUT%"
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, CMD).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=yes\r\n", "\"%GITHUB_OUTPUT%\""),
            unknown("\"%GITHUB_OUTPUT%\""),
            unknown("\"%GITHUB_OUTPUT%\""),
            unknown("\"%GITHUB_OUTPUT%\""),
            unknown("\"%GITHUB_OUTPUT%\""),
        ]
    );
}

#[test]
fn a_script_that_jumps_to_a_label_writes_unknown_text() {
    let script = indoc! {r#"
        echo ran=yes>>"%GITHUB_OUTPUT%"
        goto :done
        :done
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, CMD).runner_files,
        expected: vec![(
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            "\"%GITHUB_OUTPUT%\""
        )]
    );
}

#[test]
fn a_command_that_names_a_runner_file_as_an_argument_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        echo a=yes>>"%GITHUB_OUTPUT%"
        copy /y result.txt "%GITHUB_OUTPUT%"
        type "%GITHUB_OUTPUT%"
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, CMD).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=yes\r\n", "\"%GITHUB_OUTPUT%\""),
            unknown("\"%GITHUB_OUTPUT%\""),
        ]
    );
}

#[test]
fn a_handle_digit_before_a_redirection_takes_the_stream_of_that_handle() {
    let script = indoc! {r#"
        echo debug 2> "%GITHUB_OUTPUT%"
        echo key=ok>> "%GITHUB_OUTPUT%"
        echo count=1>> "%GITHUB_OUTPUT%"
    "#};
    let reading = read(script, CMD);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![printed("debug \r\n", "debug ")],
            vec![
                (
                    RunnerFile::Output,
                    RunnerFileWriteMode::Truncate,
                    Some(String::new()),
                    "\"%GITHUB_OUTPUT%\""
                ),
                appended(RunnerFile::Output, "key=ok\r\n", "\"%GITHUB_OUTPUT%\""),
                appended(RunnerFile::Output, "count=\r\n", "\"%GITHUB_OUTPUT%\""),
            ]
        )
    );
}

#[test]
fn a_bang_expansion_reads_a_variable_only_with_delayed_expansion_on() {
    let script = indoc! {r#"
        echo !OFF_AT_START!
        setlocal EnableDelayedExpansion
        echo !TURNED_ON!
        setlocal DisableDelayedExpansion
        echo !TURNED_OFF!
        endlocal
        echo !ON_AGAIN!
        if "%1"=="x" setlocal DisableDelayedExpansion
        echo !EITHER!
    "#};
    let mut expected = reads(&["TURNED_ON", "ON_AGAIN"]);
    expected.push((EnvironmentVariableAccess::OtherForm, "EITHER"));
    similar_asserts::assert_eq!(actual: read(script, CMD).variables, expected: expected);
}
