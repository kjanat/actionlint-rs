use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, ScriptReaderLanguage, UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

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
