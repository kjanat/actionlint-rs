use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage, ShellDialect,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{ReadingTexts, appended, printed, read};

const BASH: ScriptReaderLanguage = ScriptReaderLanguage::PosixShell(ShellDialect::Bash);

#[test]
fn a_bash_script_reads_and_sets_variables_and_writes_the_output_file() {
    let script = indoc! {r#"
        export VERSION="${TAG#v}"
        echo "building $VERSION"
        echo "version=${VERSION}" >> "$GITHUB_OUTPUT"
        echo 'ready=true' >> "$GITHUB_OUTPUT"
    "#};
    let reading = read(script, BASH);
    similar_asserts::assert_eq!(
        actual: reading.variables,
        expected: vec![
            (EnvironmentVariableAccess::OtherForm, "export"),
            (EnvironmentVariableAccess::Set, "VERSION"),
            (EnvironmentVariableAccess::Read, "TAG"),
            (EnvironmentVariableAccess::OtherForm, "v"),
            (EnvironmentVariableAccess::OtherForm, "echo"),
            (EnvironmentVariableAccess::OtherForm, "building"),
            (EnvironmentVariableAccess::Read, "VERSION"),
            (EnvironmentVariableAccess::OtherForm, "echo"),
            (EnvironmentVariableAccess::OtherForm, "version"),
            (EnvironmentVariableAccess::Read, "VERSION"),
            (EnvironmentVariableAccess::Read, "GITHUB_OUTPUT"),
            (EnvironmentVariableAccess::OtherForm, "echo"),
            (EnvironmentVariableAccess::OtherForm, "ready"),
            (EnvironmentVariableAccess::OtherForm, "true"),
            (EnvironmentVariableAccess::Read, "GITHUB_OUTPUT"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![(None, "\"building $VERSION\"")],
            vec![
                (
                    RunnerFile::Output,
                    RunnerFileWriteMode::Append,
                    None,
                    "\"$GITHUB_OUTPUT\""
                ),
                appended(RunnerFile::Output, "ready=true\n", "\"$GITHUB_OUTPUT\""),
            ]
        )
    );
}

#[test]
fn literal_commands_print_and_write_their_text() {
    let script = indoc! {r#"
        printf '::warning::fine\n::debug::%s\n' 'next'
        echo -n "no newline"
        cat <<'EOF' >> "${GITHUB_STEP_SUMMARY}"
        ## Summary $literal
        EOF
        { echo 'a=1'; printf 'b=2\n'; } >> $GITHUB_ENV
        echo 'c=3' | tee -a "$GITHUB_STATE"
        echo 'hidden' >&2
        echo 'discarded' > /dev/null
    "#};
    let reading = read(script, BASH);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed(
                    indoc! {"
                        ::warning::fine
                        ::debug::next
                    "},
                    r"'::warning::fine\n::debug::%s\n' 'next'"
                ),
                printed("no newline", "\"no newline\""),
                printed("c=3\n", "'c=3'"),
            ],
            vec![
                appended(
                    RunnerFile::StepSummary,
                    "## Summary $literal\n",
                    "\"${GITHUB_STEP_SUMMARY}\""
                ),
                appended(RunnerFile::Environment, "a=1\n", "$GITHUB_ENV"),
                appended(RunnerFile::Environment, "b=2\n", "$GITHUB_ENV"),
                appended(RunnerFile::State, "c=3\n", "\"$GITHUB_STATE\""),
            ]
        )
    );
}

#[test]
fn an_unknown_command_prints_unknown_text_and_exit_ends_the_output() {
    let script = indoc! {r#"
        make build
        echo "::notice::$RESULT"
        exit 0
        echo 'unreached'
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).printed,
        expected: vec![(None, "make"), (None, "\"::notice::$RESULT\"")]
    );
}

#[test]
fn computed_names_evaluated_code_and_listings_are_reads_the_reader_cannot_list() {
    let script = indoc! {r#"
        echo "${!name}" "${!PREFIX_*}"
        eval "$command"
        env | sort
        printenv
        declare -p
        printenv HOME
        unset "$name" OTHER
        unset LITERAL
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::IndirectExpansion, "${!name"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "${!PREFIX_"),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "eval \"$command\""),
            (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "env"),
            (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "printenv"),
            (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "declare -p"),
            (UnlistedEnvironmentReadForm::UnsetOfAComputedName, "unset \"$name\" OTHER"),
        ]
    );
}

#[test]
fn templates_make_the_text_unknown() {
    let script = "echo '${{ inputs.name }}=1' >> \"$GITHUB_OUTPUT\"\n";
    similar_asserts::assert_eq!(
        actual: read(script, BASH),
        expected: ReadingTexts {
            variables: vec![
                (EnvironmentVariableAccess::OtherForm, "echo"),
                (EnvironmentVariableAccess::Read, "GITHUB_OUTPUT"),
            ],
            unlisted: Vec::new(),
            printed: Vec::new(),
            runner_files: vec![(
                RunnerFile::Output,
                RunnerFileWriteMode::Append,
                None,
                "\"$GITHUB_OUTPUT\""
            )],
        }
    );
}

#[test]
fn sh_echo_reads_backslash_escapes() {
    let script = "echo 'a\\tb'\n";
    similar_asserts::assert_eq!(
        actual: (
            read(script, ScriptReaderLanguage::PosixShell(ShellDialect::Sh)).printed,
            read(script, BASH).printed
        ),
        expected: (
            vec![printed("a\tb\n", "'a\\tb'")],
            vec![printed("a\\tb\n", "'a\\tb'")]
        )
    );
}
