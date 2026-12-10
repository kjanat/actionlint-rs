use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const PHP: ScriptReaderLanguage = ScriptReaderLanguage::Php;

#[test]
fn a_php_script_reads_variables_echoes_and_appends_to_the_output_file() {
    let script = indoc! {r#"
        <?php
        $version = getenv('VERSION');
        $token = $_ENV['TOKEN'];
        putenv('MODE=release');
        echo "::notice::Built\n";
        echo "version=$version\n";
        file_put_contents(getenv('GITHUB_OUTPUT'), "ready=true\n", FILE_APPEND);
        $summary = fopen(getenv('GITHUB_STEP_SUMMARY'), 'w');
        fwrite($summary, '# Report');
        ?>
        Done
    "#};
    let reading = read(script, PHP);
    let mut variables = reads(&["VERSION", "TOKEN"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built\n", "\"::notice::Built\\n\""),
                (None, "\"version=$version\\n\""),
                printed("Done\n", "Done\n"),
            ],
            vec![
                appended(RunnerFile::Output, "ready=true\n", "getenv('GITHUB_OUTPUT')"),
                (
                    RunnerFile::StepSummary,
                    RunnerFileWriteMode::Truncate,
                    Some(String::new()),
                    "fopen"
                ),
                appended(RunnerFile::StepSummary, "# Report", "$summary"),
            ]
        )
    );
}

#[test]
fn computed_keys_the_whole_environment_and_eval_are_unlisted_reads() {
    let script = indoc! {r#"
        <?php
        $value = getenv($name);
        $all = getenv();
        print_r($_ENV);
        eval($code);
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PHP).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::ComputedName, "$name"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "getenv"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "$_ENV"),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "eval"),
        ]
    );
}
