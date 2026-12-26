use actionlint_run_script_reading::EnvironmentVariableAccess;
use actionlint_run_script_reading::RunnerFile;
use actionlint_run_script_reading::RunnerFileWriteMode;
use actionlint_run_script_reading::ScriptReaderLanguage;
use actionlint_run_script_reading::UnlistedEnvironmentReadForm;
use indoc::indoc;

use crate::appended;
use crate::printed;
use crate::read;
use crate::reads;

const JAVASCRIPT: ScriptReaderLanguage = ScriptReaderLanguage::JavaScript;

#[test]
fn a_node_script_reads_variables_destructures_the_environment_and_appends_to_files() {
    let script = indoc! {r#"
        const fs = require('fs');
        const { VERSION, TOKEN: token, REGION = 'eu' } = process.env;
        const home = process.env.HOME;
        process.env['MODE'] = 'release';
        fs.appendFileSync(process.env.GITHUB_OUTPUT, 'ready=true\n');
        const summary = process.env['GITHUB_STEP_SUMMARY'];
        fs.writeFileSync(summary, '# Report\n', { flag: 'a' });
        console.log('::notice::Built', 'now');
        console.log(`version=${VERSION}`);
    "#};
    let reading = read(script, JAVASCRIPT);
    let mut variables = vec![
        (EnvironmentVariableAccess::OtherForm, "VERSION"),
        (EnvironmentVariableAccess::Read, "TOKEN"),
        (EnvironmentVariableAccess::OtherForm, "REGION"),
    ];
    variables.extend(reads(&["HOME"]));
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built now\n", "'::notice::Built', 'now'"),
                (None, "`version=${VERSION}`"),
            ],
            vec![
                appended(RunnerFile::Output, "ready=true\n", "process.env.GITHUB_OUTPUT"),
                appended(RunnerFile::StepSummary, "# Report\n", "summary"),
            ]
        )
    );
}

#[test]
fn deno_and_bun_read_their_environment_objects() {
    let script = indoc! {r#"
        const port = Deno.env.get("PORT");
        Deno.env.set("MODE", "test");
        const name = Bun.env.NAME;
        await Deno.writeTextFile(Deno.env.get("GITHUB_OUTPUT")!, "ok=1\n", { append: true });
    "#};
    let reading = read(script, JAVASCRIPT);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.runner_files),
        expected: (
            vec![
                (EnvironmentVariableAccess::Read, "PORT"),
                (EnvironmentVariableAccess::Set, "MODE"),
                (EnvironmentVariableAccess::Read, "NAME"),
                (EnvironmentVariableAccess::Read, "GITHUB_OUTPUT"),
            ],
            vec![(
                RunnerFile::Output,
                RunnerFileWriteMode::Append,
                Some("ok=1\n".to_owned()),
                "Deno.env.get(\"GITHUB_OUTPUT\")!"
            )]
        )
    );
}

#[test]
fn computed_keys_spreads_and_eval_are_unlisted_reads() {
    let script = indoc! {r#"
        const value = process.env[key];
        const copy = { ...process.env };
        const { A, ...rest } = process.env;
        eval(code);
    "#};
    let reading = read(script, JAVASCRIPT);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.unlisted),
        expected: (
            vec![(EnvironmentVariableAccess::OtherForm, "A")],
            vec![
                (UnlistedEnvironmentReadForm::ComputedName, "process.env["),
                (UnlistedEnvironmentReadForm::WholeEnvironment, "process.env"),
                (UnlistedEnvironmentReadForm::WholeEnvironment, "...rest"),
                (UnlistedEnvironmentReadForm::EvaluatedCode, "eval"),
            ]
        )
    );
}

#[test]
fn a_template_literal_reads_the_variables_of_its_expressions_and_a_template_behind_an_escape_is_unknown()
 {
    let script = indoc! {r#"
        console.log(`${process.env.HEAD_REF}`);
        console.log('::notic\${{ inputs.suffix }}');
    "#};
    let reading = read(script, JAVASCRIPT);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.printed),
        expected: (
            reads(&["HEAD_REF"]),
            vec![
                (None, "`${process.env.HEAD_REF}`"),
                (None, "'::notic\\${{ inputs.suffix }}'"),
            ]
        )
    );
}

#[test]
fn only_the_global_console_prints_and_a_path_binding_follows_its_variable() {
    let script = indoc! {r#"
        obj.console.log('::notice title=x');
        let p = process.env.GITHUB_OUTPUT;
        p = 'other.txt';
        fs.appendFileSync(p, 'bad\n');
        const n = fs.appendFileSync(process.env.GITHUB_ENV, 'A=1\n');
        fs.appendFileSync(n ?? 'other.txt', 'bad\n');
    "#};
    let reading = read(script, JAVASCRIPT);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![],
            vec![appended(RunnerFile::Environment, "A=1\n", "process.env.GITHUB_ENV")]
        )
    );
}

#[test]
fn a_regular_expression_literal_is_neither_code_nor_a_string() {
    let script = indoc! {r#"
        const quote = /"/;
        console.log(process.env.HEAD_REF);
        const pattern = /process.env.OTHER/g;
        const half = total / 2 / count;
        function f() { return /"[/]/; } // a "comment
        /* a "block */ const s = '/';
        console.log(process.env.TAIL_REF);
    "#};
    similar_asserts::assert_eq!(actual: read(script, JAVASCRIPT).variables, expected: reads(&["HEAD_REF", "TAIL_REF"]));
}

#[test]
fn a_script_with_letters_outside_ascii_reads_its_variables() {
    let script = indoc! {r#"
        const café = process.env.HOME; // ünïcode
        /* naïve */ const naïve = 'é' / 2;
        console.log(café, naïve, process.env.MODE);
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, JAVASCRIPT).variables,
        expected: reads(&["HOME", "MODE"])
    );
}

#[test]
fn console_output_with_placeholders_and_more_arguments_is_unknown() {
    let script = indoc! {r#"
        console.log('::%s::built', 'notice');
        console.log('100%', 'done');
        console.log('::notice::%s');
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, JAVASCRIPT).printed,
        expected: vec![
            (None, "'::%s::built', 'notice'"),
            (None, "'100%', 'done'"),
            printed("::notice::%s\n", "'::notice::%s'"),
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
        const fs = require('fs');
        fs.appendFileSync(process.env.GITHUB_OUTPUT, 'ran=1\n');
        if (process.env.DEBUG) {
          fs.appendFileSync(process.env.GITHUB_OUTPUT, 'debug\n');
        }
        function later() {
          fs.appendFileSync(process.env.GITHUB_OUTPUT, 'later\n');
        }
        process.env.DEBUG && fs.appendFileSync(process.env.GITHUB_OUTPUT, 'maybe\n');
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, JAVASCRIPT).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "process.env.GITHUB_OUTPUT"),
            unknown("process.env.GITHUB_OUTPUT"),
            unknown("process.env.GITHUB_OUTPUT"),
            unknown("process.env.GITHUB_OUTPUT"),
        ]
    );
}

#[test]
fn an_unmodelled_write_option_or_call_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        const fs = require('fs');
        fs.appendFileSync(process.env.GITHUB_OUTPUT, 'a=1\n', 'utf8');
        fs.appendFileSync(process.env.GITHUB_OUTPUT, 'b=1\n', 'utf16le');
        fs.writeFileSync(process.env.GITHUB_OUTPUT, 'c=1\n', { flag: 'r+' });
        fs.copyFileSync('result.txt', process.env.GITHUB_OUTPUT);
        Deno.writeTextFileSync(Deno.env.get('GITHUB_OUTPUT'), 'd=1\n', { append: false });
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, JAVASCRIPT).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "process.env.GITHUB_OUTPUT"),
            unknown("process.env.GITHUB_OUTPUT"),
            unknown("process.env.GITHUB_OUTPUT"),
            unknown("copyFileSync"),
            (RunnerFile::Output, RunnerFileWriteMode::Truncate, Some("d=1\n".to_owned()), "Deno.env.get('GITHUB_OUTPUT')"),
        ]
    );
}

#[test]
fn an_explicit_flag_decides_the_mode_of_an_append_call() {
    let script = indoc! {r#"
        const fs = require('fs');
        fs.writeFileSync(process.env.GITHUB_OUTPUT, 'invalid\n');
        fs.appendFileSync(process.env.GITHUB_OUTPUT, 'key=ok\n', { flag: 'w' });
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, JAVASCRIPT).runner_files,
        expected: vec![
            (
                RunnerFile::Output,
                RunnerFileWriteMode::Truncate,
                Some("invalid\n".to_owned()),
                "process.env.GITHUB_OUTPUT",
            ),
            (
                RunnerFile::Output,
                RunnerFileWriteMode::Truncate,
                Some("key=ok\n".to_owned()),
                "process.env.GITHUB_OUTPUT",
            ),
        ]
    );
}

#[test]
fn a_write_through_a_name_bound_under_a_condition_is_unknown() {
    let script = indoc! {r#"
        const fs = require('fs');
        var path = 'elsewhere';
        if (process.argv.length > 5) {
            var path = process.env.GITHUB_OUTPUT;
        }
        fs.appendFileSync(path, 'invalid\n');
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, JAVASCRIPT).runner_files,
        expected: vec![(
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            "path"
        )]
    );
}

#[test]
fn a_stream_write_names_no_file_and_bun_write_replaces_one() {
    let script = indoc! {r#"
        process.stderr.write(process.env.GITHUB_OUTPUT, 'utf8');
        Bun.write(process.env.GITHUB_OUTPUT, 'key=ok\n');
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, JAVASCRIPT).runner_files,
        expected: vec![(
            RunnerFile::Output,
            RunnerFileWriteMode::Truncate,
            Some("key=ok\n".to_owned()),
            "process.env.GITHUB_OUTPUT",
        )]
    );
}

#[test]
fn a_script_that_fails_to_parse_is_unread_with_the_message_of_the_parser() {
    similar_asserts::assert_eq!(
        actual: read("const = ;\n", JAVASCRIPT).unlisted,
        expected: vec![(
            UnlistedEnvironmentReadForm::ScriptFailsToParse {
                message: "Unexpected token".to_owned()
            },
            "="
        )]
    );
}

#[test]
fn delete_sets_a_variable_and_deno_to_object_and_new_function_are_unlisted_reads() {
    let script = indoc! {r#"
        delete process.env.OLD;
        const all = Deno.env.toObject();
        const run = new Function(code);
        process.stdout.write('::notice::done\n');
    "#};
    let reading = read(script, JAVASCRIPT);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.unlisted, reading.printed),
        expected: (
            vec![(EnvironmentVariableAccess::Set, "OLD")],
            vec![
                (UnlistedEnvironmentReadForm::WholeEnvironment, "Deno.env.toObject"),
                (UnlistedEnvironmentReadForm::EvaluatedCode, "new"),
            ],
            vec![printed("::notice::done\n", "'::notice::done\\n'")]
        )
    );
}
