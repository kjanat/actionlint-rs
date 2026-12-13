use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const PERL: ScriptReaderLanguage = ScriptReaderLanguage::Perl;

#[test]
fn a_perl_script_reads_variables_prints_and_appends_to_the_output_file() {
    let script = indoc! {r#"
        use strict;
        my $version = $ENV{VERSION};
        my $token = $ENV{'TOKEN'};
        $ENV{MODE} = 'release';
        print "::notice::Built\n";
        say 'done';
        print "version=$version\n";
        open(my $out, '>>', $ENV{GITHUB_OUTPUT}) or die "cannot open: $!";
        print $out "ready=true\n";
        print {$out} 'count=1', "\n";
    "#};
    let reading = read(script, PERL);
    let mut variables = reads(&["VERSION", "TOKEN"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built\n", "\"::notice::Built\\n\""),
                printed("done\n", "'done'"),
                (None, "\"version=$version\\n\""),
            ],
            vec![
                appended(RunnerFile::Output, "ready=true\n", "\"ready=true\\n\""),
                appended(RunnerFile::Output, "count=1\n", "'count=1', \"\\n\""),
            ]
        )
    );
}

#[test]
fn computed_keys_the_whole_hash_and_string_eval_are_unlisted_reads() {
    let script = indoc! {r#"
        my $value = $ENV{$name};
        for my $key (keys %ENV) { }
        eval $code;
        eval { risky() };
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PERL).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::ComputedName, "$ENV{$name"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "%ENV"),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "eval"),
        ]
    );
}

#[test]
fn an_interpolated_hash_element_reads_its_variable() {
    let script = "print \"$ENV{HEAD_REF}\\n\";\n";
    similar_asserts::assert_eq!(actual: read(script, PERL).variables, expected: reads(&["HEAD_REF"]));
}

#[test]
fn a_braced_hash_element_reads_its_variable_in_a_string_and_in_code() {
    let script = indoc! {r#"
        print "${ENV{HEAD_REF}}\n";
        my $base = ${ENV{BASE_REF}};
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PERL).variables,
        expected: reads(&["HEAD_REF", "BASE_REF"])
    );
}

#[test]
fn a_read_only_open_and_a_reassigned_variable_end_the_runner_file_binding() {
    let script = indoc! {r#"
        open(my $out, '>>', $ENV{GITHUB_OUTPUT}) or die;
        print $out "bad\n";
        open($out, '<', $ENV{GITHUB_OUTPUT}) or die;
        print $out "ignored\n";
        my $path = $ENV{GITHUB_OUTPUT};
        $path = 'local.txt';
        open(my $log, '>>', $path) or die;
        print $log "debug\n";
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PERL).runner_files,
        expected: vec![appended(RunnerFile::Output, "bad\n", "\"bad\\n\"")]
    );
}

#[test]
fn a_print_to_another_filehandle_prints_nothing_to_standard_output() {
    let script = indoc! {r#"
        open(my $log, '>', 'log.txt') or die;
        print {$log} "hello\n";
        print LOG "hello\n";
        print {*STDOUT} "a\n";
        print "::notice::b\n";
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PERL).printed,
        expected: vec![
            printed("a\n", "\"a\\n\""),
            printed("::notice::b\n", "\"::notice::b\\n\""),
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
        open(my $out, '>>', $ENV{GITHUB_OUTPUT}) or die;
        print $out "ran=1\n";
        if (@ARGV) {
            print $out "debug\n";
        }
        print $out "maybe\n" if $ENV{DEBUG};
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PERL).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "\"ran=1\\n\""),
            unknown("\"debug\\n\""),
            unknown("\"maybe\\n\" if $ENV{DEBUG}"),
        ]
    );
}

#[test]
fn a_format_string_or_an_unmodelled_call_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        open(my $out, '>>', $ENV{GITHUB_OUTPUT}) or die;
        print $out "a=1\n";
        printf $out "%s=1\n", 'b';
        syswrite($out, "c=1\n");
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PERL).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "\"a=1\\n\""),
            unknown("\"%s=1\\n\", 'b'"),
            unknown("syswrite"),
        ]
    );
}

#[test]
fn an_output_record_separator_makes_printed_text_unknown() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        $\ = "\n";
        open(my $out, '>>', $ENV{GITHUB_OUTPUT}) or die;
        print $out "a=1";
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PERL).runner_files,
        expected: vec![
            unknown("\"a=1\""),
        ]
    );
}

#[test]
fn a_write_through_a_name_bound_under_a_condition_is_unknown() {
    let script = indoc! {r#"
        my $path = 'elsewhere';
        if ($ARGV[0]) {
            my $path = $ENV{GITHUB_OUTPUT};
        }
        open(my $out, '>>', $path) or die;
        print $out "invalid\n";
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, PERL).runner_files,
        expected: vec![(
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            "\"invalid\\n\""
        )]
    );
}
