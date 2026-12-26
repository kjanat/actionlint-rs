use actionlint_run_script_reading::EnvironmentVariableAccess;
use actionlint_run_script_reading::RunnerFile;
use actionlint_run_script_reading::RunnerFileWriteMode;
use actionlint_run_script_reading::ScriptReaderLanguage;
use actionlint_run_script_reading::UnlistedEnvironmentReadForm;
use actionlint_run_script_reading::read_script;
use indoc::indoc;

use crate::appended;
use crate::printed;
use crate::read;
use crate::reads;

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
            (EnvironmentVariableAccess::ReadWithEscapedSpelling, "HEAD\\x5fREF"),
            (EnvironmentVariableAccess::Read, "BASE_REF"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: read_script(script, PYTHON)
            .environment_variables
            .into_iter()
            .map(|mention| mention.name)
            .collect::<Vec<_>>(),
        expected: vec!["HEAD_REF", "BASE_REF"]
    );
}

#[test]
fn an_f_string_reads_the_variables_of_its_expressions() {
    let script = indoc! {r#"
        import os
        print(f"branch={os.environ['HEAD_REF']}")
    "#};
    similar_asserts::assert_eq!(actual: read(script, PYTHON).variables, expected: reads(&["HEAD_REF"]));
}

#[test]
fn only_the_runner_file_itself_or_its_escaped_spelling_names_it() {
    let script = indoc! {r#"
        import os
        open(os.environ["GITHUB_OUTPUT"] + ".bak", "a").write("scratch\n")
        open(os.environ["GITHUB\x5fOUTPUT"], "a").write("bad\n")
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).runner_files,
        expected: vec![(
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            Some("bad\n".to_owned()),
            "open(os.environ[\"GITHUB\\x5fOUTPUT\"], \"a\")"
        )]
    );
}

#[test]
fn a_read_only_open_leaves_the_appended_runner_file_content() {
    let script = indoc! {r#"
        import os
        open(os.environ["GITHUB_OUTPUT"], "a").write("bad\n")
        with open(os.environ["GITHUB_OUTPUT"]) as check:
            print(check.read())
        with open(os.environ["GITHUB_OUTPUT"], mode="rb") as check:
            check.write("ignored\n")
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).runner_files,
        expected: vec![(
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            Some("bad\n".to_owned()),
            "open(os.environ[\"GITHUB_OUTPUT\"], \"a\")"
        )]
    );
}

#[test]
fn an_open_mode_that_python_computes_leaves_the_runner_file_unknown() {
    let script = indoc! {r#"
        import os
        with open(os.environ["GITHUB_OUTPUT"], mode) as output:
            output.write("ok=1\n")
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).runner_files,
        expected: vec![
            (RunnerFile::Output, RunnerFileWriteMode::Append, None, "open"),
            appended(RunnerFile::Output, "ok=1\n", "output"),
        ]
    );
}

#[test]
fn a_reassigned_path_variable_names_no_runner_file() {
    let script = indoc! {r#"
        import os
        path = os.environ['GITHUB_OUTPUT']
        path = 'log.txt'
        open(path, 'a').write('debug\n')
        output = open(os.environ['GITHUB_OUTPUT'], 'a')
        output = open('log.txt', 'a')
        output.write('debug\n')
    "#};
    similar_asserts::assert_eq!(actual: read(script, PYTHON).runner_files, expected: vec![]);
}

#[test]
fn imported_os_functions_and_module_aliases_read_variables() {
    let script = indoc! {r#"
        from os import getenv, environ as variables
        from os import (
            putenv as set_variable,
        )
        import os as system
        print(getenv('HEAD_REF'), variables['BASE_REF'], system.getenv('TOKEN'))
        set_variable('MODE', 'release')
    "#};
    let reading = read(script, PYTHON);
    let mut variables = reads(&["HEAD_REF", "BASE_REF", "TOKEN"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.unlisted),
        expected: (variables, vec![])
    );
}

#[test]
fn a_write_inside_a_function_or_a_condition_is_unknown_and_one_inside_with_is_known() {
    let script = indoc! {r#"
        import os

        def debug():
            open(os.environ['GITHUB_OUTPUT'], 'a').write('debug\n')

        if os.environ.get('VERBOSE'):
            open(os.environ['GITHUB_OUTPUT'], 'a').write('verbose=1\n')
        with open(os.environ['GITHUB_OUTPUT'], 'a') as output:
            output.write('key=ok\n')
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).runner_files,
        expected: vec![
            (
                RunnerFile::Output,
                RunnerFileWriteMode::Append,
                None,
                "open(os.environ['GITHUB_OUTPUT'], 'a')"
            ),
            (
                RunnerFile::Output,
                RunnerFileWriteMode::Append,
                None,
                "open(os.environ['GITHUB_OUTPUT'], 'a')"
            ),
            appended(RunnerFile::Output, "key=ok\n", "output"),
        ]
    );
}

#[test]
fn an_escaped_quote_inside_a_raw_string_keeps_the_string_open() {
    let script = indoc! {r#"
        import os
        pattern = r"\""
        print(os.getenv("HEAD_REF"))
    "#};
    similar_asserts::assert_eq!(actual: read(script, PYTHON).variables, expected: reads(&["HEAD_REF"]));
}

#[test]
fn an_environment_function_used_without_a_call_is_an_unlisted_read() {
    let script = indoc! {r#"
        import os
        read_env = os.getenv
        print(read_env('HEAD_REF'))
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).unlisted,
        expected: vec![(UnlistedEnvironmentReadForm::ComputedName, "os.getenv")]
    );
}

#[test]
fn bytes_accessors_read_variables_and_a_seek_makes_the_written_text_unknown() {
    let script = indoc! {r#"
        import os
        ref = os.getenvb(b'HEAD_REF')
        base = os.environb[b'BASE_REF']
        with open(os.environ['GITHUB_OUTPUT'], 'w') as output:
            output.write('bad\n')
            output.seek(0)
            output.write('key=ok\n')
    "#};
    let reading = read(script, PYTHON);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.runner_files),
        expected: (
            reads(&["HEAD_REF", "BASE_REF", "GITHUB_OUTPUT"]),
            vec![
                (
                    RunnerFile::Output,
                    RunnerFileWriteMode::Truncate,
                    Some(String::new()),
                    "open"
                ),
                appended(RunnerFile::Output, "bad\n", "output"),
                (RunnerFile::Output, RunnerFileWriteMode::Append, None, "seek"),
                appended(RunnerFile::Output, "key=ok\n", "output"),
            ]
        )
    );
}

#[test]
fn a_lookup_continued_on_the_next_line_inside_parentheses_or_after_a_backslash_is_read() {
    let script = indoc! {r#"
        import os
        print((os
            .getenv('HEAD_REF')))
        base = os.environ \
            ['BASE_REF']
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).variables,
        expected: reads(&["HEAD_REF", "BASE_REF"])
    );
}

#[test]
fn a_call_or_an_index_around_the_lookup_names_another_file() {
    let script = indoc! {r#"
        import os
        open(os.path.basename(os.environ['GITHUB_OUTPUT']), 'a').write('debug\n')
        open(paths[os.environ['GITHUB_OUTPUT']], 'a').write('debug\n')
        open(os.environ.get('GITHUB_OUTPUT'), 'a').write('ok=1\n')
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).runner_files,
        expected: vec![appended(RunnerFile::Output, "ok=1\n", "open(os.environ.get('GITHUB_OUTPUT'), 'a')")]
    );
}

#[test]
fn a_write_through_a_name_bound_under_a_condition_is_unknown() {
    let script = indoc! {r#"
        import os
        path = 'elsewhere'
        if False:
            path = os.environ['GITHUB_OUTPUT']
        open(path, 'a').write('invalid\n')
        output = open(path, 'a')
        output.write('invalid\n')
    "#};
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).runner_files,
        expected: vec![unknown("open(path, 'a')"), unknown("output")]
    );
}

#[test]
fn a_raw_formatted_string_keeps_its_backslashes() {
    let script = indoc! {r#"
        import os
        open(os.environ['GITHUB_OUTPUT'], 'a').write(rf"key=ok\ninvalid")
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).runner_files,
        expected: vec![appended(
            RunnerFile::Output,
            "key=ok\\ninvalid",
            "open(os.environ['GITHUB_OUTPUT'], 'a')"
        )]
    );
}

#[test]
fn an_os_alias_after_a_comma_of_an_import_reads_variables() {
    let script = indoc! {r#"
        import sys, os as environment
        import os.path as paths
        print(environment.getenv('HEAD_REF'))
        print(paths.getenv('OTHER'))
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).variables,
        expected: reads(&["HEAD_REF"])
    );
}

#[test]
fn doubled_braces_of_a_formatted_string_are_text() {
    let script = indoc! {r#"
        import os
        print(f"{{os.getenv('HEAD_REF')}}")
    "#};
    let reading = read(script, PYTHON);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.printed),
        expected: (
            Vec::new(),
            vec![printed(
                "{os.getenv('HEAD_REF')}\n",
                "f\"{{os.getenv('HEAD_REF')}}\""
            )],
        )
    );
}

#[test]
fn a_name_assigned_from_an_open_handle_writes_to_its_file() {
    let script = indoc! {r#"
        import os
        f = open(os.environ['GITHUB_OUTPUT'], 'a')
        f.write('name<<EOF\n')
        g = f
        g.write('value\nEOF\n')
        g.close()
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "name<<EOF\n", "f"),
            appended(RunnerFile::Output, concat!("value\n", "EOF\n"), "g"),
        ]
    );
}

#[test]
fn a_script_that_fails_to_parse_is_unread_with_the_message_of_the_parser() {
    similar_asserts::assert_eq!(
        actual: read("x = = 1\n", PYTHON).unlisted,
        expected: vec![(
            UnlistedEnvironmentReadForm::ScriptFailsToParse {
                message: "Expected an expression".to_owned()
            },
            "="
        )]
    );
}

#[test]
fn a_template_parses_as_a_name_and_text_around_it_is_unknown() {
    let script = indoc! {r#"
        import os
        count = ${{ inputs.count }}
        print("::notice::${{ inputs.title }}")
        del os.environ['OLD']
        os.environ.setdefault('MODE', 'release')
    "#};
    let reading = read(script, PYTHON);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.printed),
        expected: (
            vec![
                (EnvironmentVariableAccess::Set, "OLD"),
                (EnvironmentVariableAccess::Set, "MODE"),
            ],
            vec![(None, "\"::notice::${{ inputs.title }}\"")]
        )
    );
}

#[test]
fn a_star_import_from_os_reads_through_each_function() {
    let script = indoc! {r#"
        from os import *
        print(getenv('HEAD_REF'))
        unsetenv('OLD')
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PYTHON).variables,
        expected: vec![
            (EnvironmentVariableAccess::Read, "HEAD_REF"),
            (EnvironmentVariableAccess::Set, "OLD"),
        ]
    );
}
