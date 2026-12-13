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

#[test]
fn a_closing_tag_inside_a_string_leaves_the_code_open() {
    let script = "<?php echo '?>'; echo getenv('HEAD_REF');\n";
    similar_asserts::assert_eq!(actual: read(script, PHP).variables, expected: reads(&["HEAD_REF"]));
}

#[test]
fn a_closing_tag_takes_the_line_break_after_it_with_its_carriage_return() {
    let script = concat!("<?php echo \"X\";?>\r\n", "Y");
    similar_asserts::assert_eq!(
        actual: read(script, PHP).printed,
        expected: vec![printed("X", "\"X\""), printed("Y", "Y")]
    );
}

#[test]
fn a_short_echo_tag_prints_its_expression() {
    let script = "<?= getenv('HEAD_REF') ?>\n";
    let reading = read(script, PHP);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.printed),
        expected: (reads(&["HEAD_REF"]), vec![(None, "getenv('HEAD_REF')")])
    );
}

#[test]
fn a_putenv_name_spans_its_source_spelling() {
    let script = "<?php putenv('A\\\\B=1');\n";
    similar_asserts::assert_eq!(
        actual: read(script, PHP).variables,
        expected: vec![(EnvironmentVariableAccess::Set, "A\\\\B")]
    );
}

#[test]
fn a_read_only_fopen_and_a_reassigned_path_variable_write_nothing() {
    let script = indoc! {r#"
        <?php
        file_put_contents(getenv('GITHUB_OUTPUT'), "bad\n", FILE_APPEND);
        $check = fopen(getenv('GITHUB_OUTPUT'), 'r');
        fwrite($check, "ignored\n");
        $path = getenv('GITHUB_OUTPUT');
        $path = 'local.txt';
        file_put_contents($path, "debug\n");
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PHP).runner_files,
        expected: vec![appended(RunnerFile::Output, "bad\n", "getenv('GITHUB_OUTPUT')")]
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
        <?php
        file_put_contents(getenv('GITHUB_OUTPUT'), "ran=1\n", FILE_APPEND);
        if ($argc > 1) {
            file_put_contents(getenv('GITHUB_OUTPUT'), "debug\n", FILE_APPEND);
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PHP).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "getenv('GITHUB_OUTPUT')"),
            unknown("getenv('GITHUB_OUTPUT')"),
        ]
    );
}

#[test]
fn an_unmodelled_write_flag_argument_or_call_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        <?php
        file_put_contents(getenv('GITHUB_OUTPUT'), "a=1\n", FILE_APPEND | LOCK_EX);
        file_put_contents(getenv('GITHUB_OUTPUT'), "b=1\n", FILE_USE_INCLUDE_PATH);
        $out = fopen(getenv('GITHUB_OUTPUT'), 'a');
        fwrite($out, "c=1\n", 2);
        fprintf($out, "%s=1\n", 'd');
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PHP).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "getenv('GITHUB_OUTPUT')"),
            unknown("getenv('GITHUB_OUTPUT')"),
            unknown("$out"),
            unknown("fprintf"),
        ]
    );
}
