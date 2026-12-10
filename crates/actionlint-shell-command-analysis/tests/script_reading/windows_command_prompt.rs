use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, ScriptReaderLanguage, UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read};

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
