use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const PYTHON: ScriptReaderLanguage = ScriptReaderLanguage::Python;

#[test]
fn a_python_script_reads_variables_and_writes_the_output_file() {
    let script = indoc! {r#"
        import os
        from os import environ

        version = os.environ["VERSION"]
        token = os.environ.get('TOKEN', '')
        home = os.getenv("HOME")
        os.environ["MODE"] = "release"
        region = environ['REGION']
        with open(os.environ["GITHUB_OUTPUT"], "a") as output:
            output.write("ready=true\n")
            print("count=1", file=output)
        print("::notice::Built")
        print(f"version={version}")
    "#};
    let reading = read(script, PYTHON);
    let mut variables = reads(&["VERSION", "TOKEN", "HOME"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["REGION", "GITHUB_OUTPUT"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built\n", "\"::notice::Built\""),
                (None, "f\"version={version}\""),
            ],
            vec![
                appended(RunnerFile::Output, "ready=true\n", "output"),
                appended(RunnerFile::Output, "count=1\n", "\"count=1\""),
            ]
        )
    );
}

#[test]
fn a_python_path_variable_and_an_inline_open_write_the_file() {
    let script = indoc! {r#"
        import os
        summary = os.environ['GITHUB_STEP_SUMMARY']
        open(summary, 'w').write('# Report\n')
        print('a', 'b', sep='-', end='')
    "#};
    let reading = read(script, PYTHON);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![printed("a-b", "'a', 'b'")],
            vec![(
                RunnerFile::StepSummary,
                RunnerFileWriteMode::Truncate,
                Some("# Report\n".to_owned()),
                "open(summary, 'w')"
            )]
        )
    );
}

#[test]
fn computed_keys_whole_environment_copies_and_eval_are_unlisted_reads() {
    let script = indoc! {r#"
        import os
        value = os.environ[name]
        settings = dict(os.environ)
        other = os.getenv(key)
        eval(source)
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::ComputedName, "os.environ["),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "os.environ"),
            (UnlistedEnvironmentReadForm::ComputedName, "key"),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "eval"),
        ]
    );
}

#[test]
fn a_name_spelled_with_escapes_is_a_mention_in_another_form() {
    let script = indoc! {r#"
        import os
        print(os.environ['HEAD\x5fREF'], os.environ['BASE_REF'])
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).variables,
        expected: vec![
            (EnvironmentVariableAccess::OtherForm, "HEAD\\x5fREF"),
            (EnvironmentVariableAccess::Read, "BASE_REF"),
        ]
    );
}
