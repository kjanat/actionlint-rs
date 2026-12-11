use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, ScriptReaderLanguage, UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const RUBY: ScriptReaderLanguage = ScriptReaderLanguage::Ruby;

#[test]
fn a_ruby_script_reads_variables_prints_and_appends_to_the_output_file() {
    let script = indoc! {r#"
        version = ENV['VERSION']
        token = ENV.fetch('TOKEN')
        ENV["MODE"] = "release"
        puts "::notice::Built"
        puts "version=#{version}"
        File.open(ENV['GITHUB_OUTPUT'], 'a') do |file|
          file.puts 'ready=true'
          file << "count=1\n"
        end
    "#};
    let reading = read(script, RUBY);
    let mut variables = reads(&["VERSION", "TOKEN"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built\n", "\"::notice::Built\""),
                (None, "\"version=#{version}\""),
            ],
            vec![
                appended(RunnerFile::Output, "ready=true\n", "file"),
                appended(RunnerFile::Output, "count=1\n", "file"),
            ]
        )
    );
}

#[test]
fn a_ruby_file_write_with_append_mode_appends() {
    let script = "File.write(ENV['GITHUB_ENV'], \"A=1\\n\", mode: 'a')\n";
    similar_asserts::assert_eq!(
        actual: read(script, RUBY).runner_files,
        expected: vec![appended(RunnerFile::Environment, "A=1\n", "ENV['GITHUB_ENV']")]
    );
}

#[test]
fn computed_keys_whole_environment_reads_and_eval_are_unlisted_reads() {
    let script = indoc! {r#"
        value = ENV[name]
        ENV.each { |key, value| puts key }
        eval(code)
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUBY).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::ComputedName, "ENV["),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "ENV"),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "eval"),
        ]
    );
}

#[test]
fn an_interpolation_reads_the_variables_of_its_expression() {
    let script = "puts \"#{ENV['HEAD_REF']}\"\n";
    similar_asserts::assert_eq!(actual: read(script, RUBY).variables, expected: reads(&["HEAD_REF"]));
}
