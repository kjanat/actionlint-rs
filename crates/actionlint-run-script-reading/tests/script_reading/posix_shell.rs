use std::time::Duration;
use std::time::Instant;

use actionlint_project_model::step_shells::ShellDialect;
use actionlint_run_script_reading::EnvironmentVariableAccess;
use actionlint_run_script_reading::RunnerFile;
use actionlint_run_script_reading::RunnerFileWriteMode;
use actionlint_run_script_reading::ScriptReaderLanguage;
use actionlint_run_script_reading::UnlistedEnvironmentReadForm;
use indoc::indoc;

use crate::ReadingTexts;
use crate::appended;
use crate::printed;
use crate::read;
use crate::reads;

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
            (EnvironmentVariableAccess::Set, "VERSION"),
            (EnvironmentVariableAccess::Read, "TAG"),
            (EnvironmentVariableAccess::Read, "VERSION"),
            (EnvironmentVariableAccess::Read, "VERSION"),
            (EnvironmentVariableAccess::Read, "GITHUB_OUTPUT"),
            (EnvironmentVariableAccess::OtherForm, "'ready=true'"),
            (EnvironmentVariableAccess::OtherForm, "'ready=true'"),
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
fn computed_names_evaluated_code_listings_and_envsubst_are_reads_the_reader_cannot_list() {
    let script = indoc! {r#"
        echo "${!name}" "${!PREFIX_*}"
        eval "$command"
        env | sort
        printenv
        declare -p
        printenv HOME
        unset "$name" OTHER
        unset LITERAL
        LC_ALL=C envsubst < template
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::IndirectExpansion, "${!name}"),
            (
                UnlistedEnvironmentReadForm::NamesWithPrefix("PREFIX_".to_owned()),
                "${!PREFIX_*}",
            ),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "eval \"$command\""),
            (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "env"),
            (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "printenv"),
            (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "declare -p"),
            (UnlistedEnvironmentReadForm::UnsetOfAComputedName, "unset \"$name\" OTHER"),
            (UnlistedEnvironmentReadForm::ComputedName, "envsubst"),
        ]
    );
}

#[test]
fn templates_make_the_text_unknown() {
    let script = "echo '${{ inputs.name }}=1' >> \"$GITHUB_OUTPUT\"\n";
    similar_asserts::assert_eq!(
        actual: read(script, BASH),
        expected: ReadingTexts {
            variables: vec![(EnvironmentVariableAccess::Read, "GITHUB_OUTPUT")],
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

#[test]
fn a_backslash_that_ends_the_script_inside_backticks_ends_the_word_with_the_script() {
    let script = "echo hello > `\\";
    similar_asserts::assert_eq!(actual: read(script, BASH).printed, expected: vec![]);
}

#[test]
fn groups_nested_deeper_than_the_parser_follows_are_a_script_that_fails_to_parse() {
    let script = format!("{}echo a\n", "{ ".repeat(2_000));
    similar_asserts::assert_eq!(
        actual: read(&script, BASH)
            .unlisted
            .into_iter()
            .map(|(form, _)| form)
            .collect::<Vec<_>>(),
        expected: vec![UnlistedEnvironmentReadForm::ScriptFailsToParse {
            message: "AST nesting too deep (parser stack budget exhausted)".to_owned(),
        }]
    );
}

#[test]
fn opening_braces_print_as_text_and_a_brace_expansion_prints_unknown_text() {
    let script = indoc! {r#"
        echo {{{{{ x{y
        echo {a,b}
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).printed,
        expected: vec![printed("{{{{{ x{y\n", "{{{{{ x{y"), (None, "{a,b}")]
    );
}

#[test]
fn a_word_of_50000_opening_braces_is_past_the_reading_limit_without_a_parse() {
    let script = format!("echo {} x{{y\n", "{".repeat(50_000));
    let started = Instant::now();
    let reading = read(&script, BASH);
    let elapsed = started.elapsed();
    similar_asserts::assert_eq!(
        actual: (reading.unlisted, reading.printed),
        expected: (
            vec![(
                UnlistedEnvironmentReadForm::UnclosedOpeningBracesPastTheReadingLimit,
                "{"
            )],
            Vec::new()
        )
    );
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
}

#[test]
fn substitutions_nested_deeper_than_the_parser_follows_are_a_script_that_fails_to_parse() {
    let script = format!("echo {}\n", "$(".repeat(100_000));
    similar_asserts::assert_eq!(
        actual: read(&script, BASH)
            .unlisted
            .into_iter()
            .map(|(form, _)| form)
            .collect::<Vec<_>>(),
        expected: vec![UnlistedEnvironmentReadForm::ScriptFailsToParse {
            message: "syntax error: unterminated command substitution".to_owned(),
        }]
    );
}

#[test]
fn a_backslash_c_escape_ends_the_output_of_echo_and_printf() {
    let script = indoc! {r#"
        echo -e 'name=value\c' 'ignored' >> "$GITHUB_OUTPUT"
        echo suffix >> "$GITHUB_OUTPUT"
        printf '%b|%s\n' 'x\cy' 'z'
    "#};
    let reading = read(script, BASH);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![printed("x", r"'%b|%s\n' 'x\cy' 'z'")],
            vec![
                appended(RunnerFile::Output, "name=value", "\"$GITHUB_OUTPUT\""),
                appended(RunnerFile::Output, "suffix\n", "\"$GITHUB_OUTPUT\""),
            ]
        )
    );
}

#[test]
fn shell_options_list_no_variables_and_the_listing_forms_of_the_builtins_do() {
    let script = indoc! {r#"
        set -eu
        set -o pipefail
        export -n NAME
        set
        export -p
        declare -x
    "#};
    let reading = read(script, BASH);
    similar_asserts::assert_eq!(
        actual: (reading.unlisted, reading.printed),
        expected: (
            vec![
                (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "set"),
                (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "export -p"),
                (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "declare -x"),
            ],
            vec![(None, "set"), (None, "export"), (None, "declare")]
        )
    );
}

#[test]
fn a_command_that_runs_under_a_condition_writes_unknown_text_and_its_exit_ends_nothing() {
    let script = indoc! {r#"
        if false; then echo 'invalid' >> "$GITHUB_OUTPUT"; fi
        echo 'key=ok' >> "$GITHUB_OUTPUT"
        true || exit 0
        echo '::notice::after'
        false &&
          echo 'maybe=1' >> "$GITHUB_ENV"
    "#};
    let reading = read(script, BASH);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                (None, "false"),
                printed("::notice::after\n", "'::notice::after'"),
                (None, "false"),
            ],
            vec![
                (
                    RunnerFile::Output,
                    RunnerFileWriteMode::Append,
                    None,
                    "\"$GITHUB_OUTPUT\""
                ),
                appended(RunnerFile::Output, "key=ok\n", "\"$GITHUB_OUTPUT\""),
                (
                    RunnerFile::Environment,
                    RunnerFileWriteMode::Append,
                    None,
                    "\"$GITHUB_ENV\""
                ),
            ]
        )
    );
}

#[test]
fn a_redirection_opens_its_file_once_whatever_the_command_prints() {
    let script = indoc! {r#"
        { echo 'value<<EOF'; echo 'payload'; echo 'EOF'; } > "$GITHUB_OUTPUT"
        echo bad >> "$GITHUB_ENV"; : > "$GITHUB_ENV"
        echo hidden 2> "$GITHUB_STATE"
        echo bad >/dev/null | tee "$GITHUB_STEP_SUMMARY"
        : | tee "$GITHUB_STATE"
        grep x > "$GITHUB_PATH" | sort
        cat <<'EOF' </dev/null
        ::notice title=x
        EOF
    "#};
    let truncated = |file, destination| {
        (
            file,
            RunnerFileWriteMode::Truncate,
            Some(String::new()),
            destination,
        )
    };
    let reading = read(script, BASH);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![printed("hidden\n", "hidden"), (None, "grep")],
            vec![
                truncated(RunnerFile::Output, "\"$GITHUB_OUTPUT\""),
                appended(RunnerFile::Output, "value<<EOF\n", "\"$GITHUB_OUTPUT\""),
                appended(RunnerFile::Output, "payload\n", "\"$GITHUB_OUTPUT\""),
                appended(RunnerFile::Output, "EOF\n", "\"$GITHUB_OUTPUT\""),
                appended(RunnerFile::Environment, "bad\n", "\"$GITHUB_ENV\""),
                truncated(RunnerFile::Environment, "\"$GITHUB_ENV\""),
                truncated(RunnerFile::State, "\"$GITHUB_STATE\""),
                truncated(RunnerFile::StepSummary, "\"$GITHUB_STEP_SUMMARY\""),
                truncated(RunnerFile::State, "\"$GITHUB_STATE\""),
                (
                    RunnerFile::Path,
                    RunnerFileWriteMode::Truncate,
                    None,
                    "\"$GITHUB_PATH\""
                ),
            ]
        )
    );
}

#[test]
fn a_quoted_command_name_a_prefixed_unset_operand_set_and_a_redirection_first_are_unlisted_reads() {
    let script = indoc! {r#"
        "eval" "$code"
        unset "HEAD_${suffix}"
        set > saved.env
        <template.txt envsubst
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::EvaluatedCode, "\"eval\" \"$code\""),
            (UnlistedEnvironmentReadForm::UnsetOfAComputedName, "unset \"HEAD_${suffix}\""),
            (UnlistedEnvironmentReadForm::EnvironmentListingCommand, "set"),
            (UnlistedEnvironmentReadForm::ComputedName, "envsubst"),
        ]
    );
}

#[test]
fn a_read_after_quoted_braces_an_empty_or_split_delimiter_or_a_positional_operand_is_read() {
    let reads_of_name = |script: &str| {
        read(script, BASH)
            .variables
            .into_iter()
            .filter(|(access, name)| *access == EnvironmentVariableAccess::Read && *name == "NAME")
            .count()
    };
    let scripts = [
        indoc! {r#"
            echo ${A:-"}"} "it's $NAME"
        "#},
        concat!("cat <<''\n", "it's literal\n", "\n", "echo \"$NAME\"\n"),
        indoc! {r#"
            echo ${1:- #$NAME}
        "#},
        concat!("cat <<EO\\\n", "F\n", "body\n", "EOF\n", "echo \"$NAME\"\n"),
    ];
    similar_asserts::assert_eq!(actual: scripts.map(reads_of_name), expected: [1, 1, 1, 1]);
}

#[test]
fn tee_with_its_own_input_writes_unknown_text_and_noexec_ends_the_writes() {
    let script = indoc! {r#"
        printf 'invalid\n' | tee "$GITHUB_OUTPUT" < /dev/null
        set -n
        echo invalid >> "$GITHUB_OUTPUT"
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).runner_files,
        expected: vec![(
            RunnerFile::Output,
            RunnerFileWriteMode::Truncate,
            None,
            "\"$GITHUB_OUTPUT\""
        )]
    );
}

#[test]
fn a_command_that_a_function_of_the_script_shadows_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        echo() { :; }
        echo invalid >> "$GITHUB_OUTPUT"
        function printf { :; }
        printf 'invalid\n' >> "$GITHUB_OUTPUT"
        tee () { :; }
        echo invalid | tee -a "$GITHUB_OUTPUT"
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).runner_files,
        expected: vec![
            unknown("\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
        ]
    );
}

#[test]
fn a_write_inside_a_function_a_loop_or_a_case_has_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        echo 'ran=1' >> "$GITHUB_OUTPUT"
        write_later() {
          echo 'later=1' >> "$GITHUB_OUTPUT"
        }
        function write_named {
          echo 'named=1' >> "$GITHUB_OUTPUT"
        }
        for item in a b; do
          echo "item=$item" >> "$GITHUB_OUTPUT"
        done
        while false; do echo 'loop=1' >> "$GITHUB_OUTPUT"; done
        case "$1" in
          a) echo 'case=1' >> "$GITHUB_OUTPUT" ;;
        esac
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
        ]
    );
}

#[test]
fn a_command_that_names_a_runner_file_as_an_argument_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        echo 'a=1' >> "$GITHUB_OUTPUT"
        cp result.txt "$GITHUB_OUTPUT"
        sed -i 's/a/b/' "$GITHUB_OUTPUT"
        tee -a "$GITHUB_OUTPUT" <<'EOF'
        c=1
        EOF
        cat "$GITHUB_OUTPUT"
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
            unknown("\"$GITHUB_OUTPUT\""),
        ]
    );
}

#[test]
fn an_indirect_positional_parameter_is_an_unlisted_read_and_a_quoted_unset_name_names_the_variable()
{
    let script = indoc! {r#"
        echo "${!1}"
        unset HEA"D_REF"
        unset 'B'
        unset C
    "#};
    let reading = read(script, BASH);
    similar_asserts::assert_eq!(
        actual: (reading.unlisted, reading.variables),
        expected: (
            vec![(UnlistedEnvironmentReadForm::IndirectExpansion, "${!1}")],
            vec![
                (EnvironmentVariableAccess::OtherForm, r#"HEA"D_REF""#),
                (EnvironmentVariableAccess::OtherForm, "'B'"),
                (EnvironmentVariableAccess::OtherForm, "C"),
            ]
        )
    );
}

#[test]
fn an_expanded_name_that_a_builtin_assigns_is_a_read_the_reader_cannot_list() {
    let script = indoc! {r#"
        read -r HEA"D_REF" <<< changed
        read -r -p "Enter a name: " NAME
        declare "$name"=1 B=2
        local msg="a b" count+=1
        printf -v "$target" '%s' x
        printf '%s\n' HEA"D_REF"
        getopts "ab:" opt
        mapfile -t B\C < lines.txt
        read -r <<< changed HEA"D_REF"
        read <<< changed
        env=production
    "#};
    let assignment =
        |builtin: &str| UnlistedEnvironmentReadForm::AssignmentToAComputedName(builtin.to_owned());
    similar_asserts::assert_eq!(
        actual: read(script, BASH).unlisted,
        expected: vec![
            (assignment("declare"), r#"declare "$name"=1 B=2"#),
            (assignment("printf"), r#"printf -v "$target" '%s' x"#),
            (assignment("mapfile"), r"mapfile -t B\C"),
        ]
    );
}

#[test]
fn an_ansi_c_quoted_delimiter_keeps_the_here_document_body_as_text() {
    let script = concat!("cat <<$'END'\n", "$B\n", "END\n", "echo \"$C\"\n");
    similar_asserts::assert_eq!(
        actual: read(script, BASH)
            .variables
            .into_iter()
            .filter(|(access, _)| *access == EnvironmentVariableAccess::Read)
            .collect::<Vec<_>>(),
        expected: reads(&["C"])
    );
}

#[test]
fn a_here_document_line_that_continues_onto_its_delimiter_fails_to_parse() {
    let script = concat!("cat <<EOF\n", "foo\\\n", "EOF\n", "it's literal\n", "EOF\n");
    similar_asserts::assert_eq!(
        actual: read(script, BASH)
            .unlisted
            .into_iter()
            .map(|(form, _)| form)
            .collect::<Vec<_>>(),
        expected: vec![UnlistedEnvironmentReadForm::ScriptFailsToParse {
            message: "syntax error: unterminated single quote".to_owned(),
        }]
    );
}

#[test]
fn a_shell_that_runs_a_script_argument_is_evaluated_code() {
    let script = indoc! {r#"
        bash -c 'echo "$NAME"'
        sudo sh -ec 'echo "$NAME"'
        bash script.sh
        echo bash
        bash -o pipefail -e script.sh 2> errors.log
        bash -e <<'EOF'
        echo "$NAME"
        EOF
        echo 'echo "$NAME"' | sh
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).unlisted,
        expected: vec![
            (
                UnlistedEnvironmentReadForm::EvaluatedCode,
                r#"bash -c 'echo "$NAME"'"#
            ),
            (
                UnlistedEnvironmentReadForm::EvaluatedCode,
                r#"sh -ec 'echo "$NAME"'"#
            ),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "bash -e"),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "sh"),
        ]
    );
}

#[test]
fn a_subshell_writes_its_runner_files_and_exec_redirections_make_them_unknown() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        echo invalid >> "$GITHUB_OUTPUT"; (echo key=ok > "$GITHUB_OUTPUT")
        exec 3>>"$GITHUB_OUTPUT"
        printf 'value\nEOF\n' >&3
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "invalid\n", "\"$GITHUB_OUTPUT\""),
            (
                RunnerFile::Output,
                RunnerFileWriteMode::Truncate,
                Some("key=ok\n".to_owned()),
                "\"$GITHUB_OUTPUT\""
            ),
            unknown("\"$GITHUB_OUTPUT\""),
        ]
    );
}

#[test]
fn a_computed_printenv_name_and_a_command_in_a_case_arm_are_reads_the_reader_cannot_list() {
    let script = indoc! {r#"
        printenv "$VARIABLE_NAME"
        printenv HOME
        case x in x) envsubst < template.txt;; esac
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, BASH).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::ComputedName, "printenv \"$VARIABLE_NAME\""),
            (UnlistedEnvironmentReadForm::ComputedName, "envsubst"),
        ]
    );
}

#[test]
fn an_exit_inside_a_subshell_ends_only_the_subshell() {
    let script = indoc! {r#"
        echo invalid > "$GITHUB_OUTPUT"
        (exit 0)
        echo key=ok > "$GITHUB_OUTPUT"
    "#};
    let truncated = |text: &str| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Truncate,
            Some(text.to_owned()),
            "\"$GITHUB_OUTPUT\"",
        )
    };
    similar_asserts::assert_eq!(
        actual: read(script, BASH).runner_files,
        expected: vec![truncated("invalid\n"), truncated("key=ok\n")]
    );
}

#[test]
fn evaluated_code_writes_unknown_text_to_every_runner_file() {
    let script = indoc! {r#"
        echo invalid > "$GITHUB_OUTPUT"
        eval 'echo key=ok > "$GITHUB_OUTPUT"'
    "#};
    let mut expected = vec![(
        RunnerFile::Output,
        RunnerFileWriteMode::Truncate,
        Some("invalid\n".to_owned()),
        "\"$GITHUB_OUTPUT\"",
    )];
    expected.extend(RunnerFile::ALL.map(|file| {
        (
            file,
            RunnerFileWriteMode::Append,
            None,
            "eval 'echo key=ok > \"$GITHUB_OUTPUT\"'",
        )
    }));
    similar_asserts::assert_eq!(actual: read(script, BASH).runner_files, expected: expected);
}
