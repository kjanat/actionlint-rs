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

const RUST: ScriptReaderLanguage = ScriptReaderLanguage::Rust;

#[test]
fn a_rust_script_reads_variables_prints_and_appends_to_the_output_file() {
    let script = indoc! {r#"
        use std::env;
        use std::fs::OpenOptions;
        use std::io::Write;

        fn main() {
            let version = env::var("VERSION").unwrap();
            let token = std::env::var_os("TOKEN");
            env::set_var("MODE", "release");
            println!("::notice::Built {{fast}}");
            println!("version={version}");
            let mut output = OpenOptions::new()
                .append(true)
                .open(env::var("GITHUB_OUTPUT").unwrap())
                .unwrap();
            writeln!(output, "ready=true").unwrap();
        }
    "#};
    let reading = read(script, RUST);
    let mut variables = reads(&["VERSION", "TOKEN"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built {fast}\n", "\"::notice::Built {{fast}}\""),
                (None, "\"version={version}\""),
            ],
            vec![appended(RunnerFile::Output, "ready=true\n", "\"ready=true\"")]
        )
    );
}

#[test]
fn computed_names_and_whole_environment_reads_are_unlisted_reads() {
    let script = indoc! {r#"
        let value = env::var(&name);
        for (key, value) in env::vars() {}
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUST).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::ComputedName, "&name"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "env::vars("),
        ]
    );
}

#[test]
fn functions_and_module_aliases_imported_from_std_env_read_variables() {
    let script = indoc! {r#"
        use std::env::var;
        use std::env::{remove_var, set_var as put};
        use std::env as environment;

        fn main() {
            let head = var("HEAD_REF");
            put("MODE", "release");
            remove_var("OLD");
            let token = environment::var("TOKEN");
        }
    "#};
    let reading = read(script, RUST);
    let mut variables = reads(&["HEAD_REF"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.push((EnvironmentVariableAccess::Set, "OLD"));
    variables.extend(reads(&["TOKEN"]));
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.unlisted),
        expected: (variables, vec![])
    );
}

#[test]
fn a_function_named_var_without_an_import_from_std_env_reads_nothing() {
    let script = indoc! {r#"
        fn var(name: &str) -> String { name.to_owned() }
        let value = var("HEAD_REF");
    "#};
    similar_asserts::assert_eq!(actual: read(script, RUST).variables, expected: vec![]);
}

#[test]
fn file_open_reads_and_file_create_truncates_the_file_it_names() {
    let script = indoc! {r#"
        let mut output = OpenOptions::new()
            .append(true)
            .open(env::var("GITHUB_OUTPUT").unwrap())
            .unwrap();
        writeln!(output, "bad").unwrap();
        let check = File::open(env::var("GITHUB_OUTPUT").unwrap()).unwrap();
        let mut output = File::create("local.txt").unwrap();
        writeln!(output, "debug").unwrap();
        let mut summary = File::create(env::var("GITHUB_STEP_SUMMARY").unwrap()).unwrap();
        writeln!(summary, "report").unwrap();
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUST).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "bad\n", "\"bad\""),
            (
                RunnerFile::StepSummary,
                RunnerFileWriteMode::Truncate,
                Some(String::new()),
                "File"
            ),
            appended(RunnerFile::StepSummary, "report\n", "\"report\""),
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
        use std::env;
        use std::fs::OpenOptions;
        use std::io::Write;

        fn main() {
            let mut output = OpenOptions::new()
                .append(true)
                .open(env::var("GITHUB_OUTPUT").unwrap())
                .unwrap();
            writeln!(output, "ran=1").unwrap();
            if env::args().count() > 1 {
                writeln!(output, "debug").unwrap();
            }
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUST).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "\"ran=1\""),
            unknown("\"debug\""),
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
        use std::env;
        use std::fs::OpenOptions;
        use std::io::Write;

        fn main() {
            let mut output = OpenOptions::new()
                .append(true)
                .open(env::var("GITHUB_OUTPUT").unwrap())
                .unwrap();
            writeln!(output, "a=1").unwrap();
            output.write(b"b=1\n").unwrap();
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUST).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "\"a=1\""),
            unknown("write"),
        ]
    );
}

#[test]
fn a_character_literal_with_a_quote_leaves_the_code_after_it_read() {
    let script = indoc! {r#"
        use std::env;

        fn first<'a>(text: &'a str) -> &'a str {
            text
        }

        fn main() {
            let quote = '"';
            let escaped = '\'';
            println!("{quote}{escaped}{}", first(&env::var("HEAD_REF").unwrap()));
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUST).variables,
        expected: reads(&["HEAD_REF"])
    );
}

#[test]
fn a_block_comment_ends_at_the_closing_of_its_own_opening_past_nested_comments() {
    let script = indoc! {r#"
        use std::env;

        fn main() {
            /* outer /* inner */ let hidden = env::var("HIDDEN"); */
            let head = env::var("HEAD_REF");
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUST).variables,
        expected: reads(&["HEAD_REF"])
    );
}

#[test]
fn a_script_that_fails_to_parse_is_unread_with_the_message_of_the_parser() {
    similar_asserts::assert_eq!(
        actual: read("fn main() { let = 1; }\n", RUST).unlisted,
        expected: vec![(
            UnlistedEnvironmentReadForm::ScriptFailsToParse {
                message: concat!(
                    "expected one of: identifier, `::`, `<`, `_`, literal, `const`, `ref`, `mut`, `&`, ",
                    "parentheses, square brackets, `..`, `const`"
                )
                .to_owned()
            },
            "="
        )]
    );
}

#[test]
fn a_glob_import_and_a_rename_of_the_module_read_variables() {
    let script = indoc! {r#"
        use std::env::*;
        use std::{env as environment};

        fn main() {
            let head = var("HEAD_REF");
            let base = environment::var("BASE_REF");
            print!("::notice::{}", head.unwrap());
            std::io::stdout().write_all(base.unwrap().as_bytes()).unwrap();
        }
    "#};
    let reading = read(script, RUST);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.printed),
        expected: (
            reads(&["HEAD_REF", "BASE_REF"]),
            vec![(None, "\"::notice::{}\"")]
        )
    );
}
