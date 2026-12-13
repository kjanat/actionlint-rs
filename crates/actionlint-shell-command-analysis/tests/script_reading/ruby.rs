use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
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

#[test]
fn a_file_open_handle_ends_with_its_block_and_a_block_parameter_shadows_it() {
    let script = indoc! {r#"
        File.open(ENV['GITHUB_OUTPUT'], 'a') { |f| f.puts 'ok=1' }
        File.open('local.txt', 'w') { |f| f.puts 'bad' }
        File.open(ENV['GITHUB_OUTPUT'], 'a') do |out|
          [1].each do |item|
            out.puts 'n=1'
          end
          ['x'].each { |out| out.puts 'shadowed' }
        end
        out.puts 'stray'
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUBY).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ok=1\n", "f"),
            (RunnerFile::Output, RunnerFileWriteMode::Append, None, "out"),
        ]
    );
}

#[test]
fn a_reassigned_path_variable_and_a_read_only_open_write_nothing() {
    let script = indoc! {r#"
        File.write(ENV['GITHUB_OUTPUT'], "bad\n", mode: 'a')
        path = ENV['GITHUB_OUTPUT']
        path = 'local.txt'
        File.write(path, "debug\n")
        File.open(ENV['GITHUB_OUTPUT']) { |f| f.write 'ignored' }
        File.open(ENV['GITHUB_OUTPUT'], 'r') { |f| puts f.read }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUBY).runner_files,
        expected: vec![appended(RunnerFile::Output, "bad\n", "ENV['GITHUB_OUTPUT']")]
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
        File.open(ENV['GITHUB_OUTPUT'], 'a') do |out|
          out.puts 'ran=1'
          if ENV['DEBUG']
            out.puts 'debug'
          end
          out.puts 'maybe' if ENV['DEBUG']
        end
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUBY).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "out"),
            unknown("out"),
            unknown("out"),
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
        File.write(ENV['GITHUB_OUTPUT'], "a=1\n", mode: 'a')
        File.write(ENV['GITHUB_OUTPUT'], "b=1\n", 3)
        File.open(ENV['GITHUB_OUTPUT'], 'a') do |out|
          out.printf("%s=1\n", 'c')
        end
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUBY).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "ENV['GITHUB_OUTPUT']"),
            unknown("ENV['GITHUB_OUTPUT']"),
            unknown("printf"),
        ]
    );
}

#[test]
fn an_output_field_separator_makes_printed_text_unknown() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        $, = '-'
        File.open(ENV['GITHUB_OUTPUT'], 'a') { |out| out.print 'a=1', "\n" }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUBY).runner_files,
        expected: vec![
            unknown("out"),
        ]
    );
}

#[test]
fn an_environment_method_with_a_key_built_from_parts_reads_a_computed_name() {
    let script = indoc! {r#"
        puts ENV.fetch('HEAD_' + 'REF')
        puts ENV.fetch('BASE_REF', 'main')
        puts ENV.key?('MODE')
    "#};
    let reading = read(script, RUBY);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.unlisted),
        expected: (
            reads(&["BASE_REF", "MODE"]),
            vec![(UnlistedEnvironmentReadForm::ComputedName, "ENV.fetch")],
        )
    );
}

#[test]
fn a_write_through_a_name_bound_under_a_condition_is_unknown() {
    let script = indoc! {r#"
        path = 'elsewhere'
        if ARGV.any?
          path = ENV['GITHUB_OUTPUT']
        end
        File.write(path, "invalid\n", mode: 'a')
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, RUBY).runner_files,
        expected: vec![(
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            "path"
        )]
    );
}
