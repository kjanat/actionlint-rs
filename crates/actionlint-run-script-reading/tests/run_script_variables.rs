use std::time::Duration;
use std::time::Instant;

use actionlint_project_model::step_shells::ShellDialect;
use actionlint_run_script_reading::ComputedNameUse;
use actionlint_run_script_reading::RunScriptReadingFailure;
use actionlint_run_script_reading::ShellVariablePlaceKind;
use actionlint_run_script_reading::UNCLOSED_OPENING_BRACE_LIMIT;
use actionlint_run_script_reading::read_run_script_variables;
use indoc::indoc;

fn places_and_texts(script: &str) -> Vec<(ShellVariablePlaceKind, String, &str)> {
    read_run_script_variables(script, ShellDialect::Bash)
        .unwrap_or_default()
        .places
        .into_iter()
        .map(|place| (place.kind, place.name, &script[place.byte_range]))
        .collect()
}

fn computed_name_uses_and_texts(script: &str) -> Vec<(ComputedNameUse, &str)> {
    read_run_script_variables(script, ShellDialect::Bash)
        .unwrap_or_default()
        .computed_name_uses
        .into_iter()
        .map(|computed| (computed.computed_name_use, &script[computed.byte_range]))
        .collect()
}

fn failure_and_text(script: &str, failure: RunScriptReadingFailure) -> (&'static str, &str) {
    match failure {
        RunScriptReadingFailure::ShellSyntaxError { byte_range, .. } => {
            ("ShellSyntaxError", &script[byte_range])
        }
        RunScriptReadingFailure::UnclosedOpeningBracesPastTheLimit { byte_range } => {
            ("UnclosedOpeningBracesPastTheLimit", &script[byte_range])
        }
    }
}

#[test]
fn a_parameter_expansion_reads_the_name_under_its_span() {
    use ShellVariablePlaceKind::Read;
    similar_asserts::assert_eq!(
        actual: places_and_texts(r#"echo "$HEAD_REF" ${HEAD_REF}x $HEAD_REFS"#),
        expected: [
            (Read, "HEAD_REF".to_owned(), "HEAD_REF"),
            (Read, "HEAD_REF".to_owned(), "HEAD_REF"),
            (Read, "HEAD_REFS".to_owned(), "HEAD_REFS"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: places_and_texts("echo ${A:-b} ${B#x} ${#C} ${!D} ${E[0]}"),
        expected: [
            (Read, "A".to_owned(), "A"),
            (Read, "B".to_owned(), "B"),
            (Read, "C".to_owned(), "C"),
            (Read, "D".to_owned(), "D"),
            (Read, "E".to_owned(), "E"),
        ]
    );
}

#[test]
fn literal_text_reads_no_variable_and_a_bare_word_names_one() {
    use ShellVariablePlaceKind::NameInAnotherForm;
    similar_asserts::assert_eq!(
        actual: places_and_texts(indoc! {r#"
            echo '$A' B --flag=C
            # ${D}
            cat <<'EOF'
            $E
            EOF
            printenv F
            [[ -v G ]]
            jq -n '$ENV.H'
        "#}),
        expected: [
            (NameInAnotherForm, "B".to_owned(), "B"),
            (NameInAnotherForm, "F".to_owned(), "F"),
            (NameInAnotherForm, "G".to_owned(), "G"),
            (NameInAnotherForm, "H".to_owned(), "'$ENV.H'"),
        ]
    );
}

#[test]
fn an_assignment_a_declaration_and_an_unset_name_the_variable() {
    use ShellVariablePlaceKind::Assignment;
    use ShellVariablePlaceKind::NameInAnotherForm;
    use ShellVariablePlaceKind::Read;
    similar_asserts::assert_eq!(
        actual: places_and_texts(indoc! {r#"
            A=1
            export B+=x;C=2
            (E=3)
            echo $A=1
            unset F
            read -r G <<< x
            read <<< x
        "#}),
        expected: [
            (Assignment, "A".to_owned(), "A"),
            (Assignment, "B".to_owned(), "B"),
            (Assignment, "C".to_owned(), "C"),
            (Assignment, "E".to_owned(), "E"),
            (Read, "A".to_owned(), "A"),
            (NameInAnotherForm, "F".to_owned(), "F"),
            (Assignment, "G".to_owned(), "G"),
            (Assignment, "REPLY".to_owned(), "read"),
        ]
    );
}

#[test]
fn a_line_continuation_inside_a_name_joins_it_in_another_form() {
    use ShellVariablePlaceKind::NameInAnotherForm;
    use ShellVariablePlaceKind::Read;
    let script = concat!("echo $HEA\\\n", "D_REF ${C}\n");
    similar_asserts::assert_eq!(
        actual: places_and_texts(script),
        expected: [
            (NameInAnotherForm, "HEAD_REF".to_owned(), "HEA\\\nD_REF"),
            (Read, "C".to_owned(), "C"),
        ]
    );
}

#[test]
fn a_template_holds_no_variable() {
    use ShellVariablePlaceKind::Read;
    similar_asserts::assert_eq!(
        actual: places_and_texts("echo ${{ env.A }}$B $${{ env.C }} ${{ env.D }}=1 ${{ env.E"),
        expected: [(Read, "B".to_owned(), "B")]
    );
}

#[test]
fn indirect_expansions_and_commands_that_take_names_as_data_use_computed_names() {
    use ComputedNameUse::CommandReadingVariablesByName;
    use ComputedNameUse::EvaluatedCode;
    use ComputedNameUse::IndirectExpansion;
    use ComputedNameUse::NamesWithPrefix;
    use ComputedNameUse::UnsetOfAComputedName;
    use ComputedNameUse::VariableListing;
    similar_asserts::assert_eq!(
        actual: computed_name_uses_and_texts(indoc! {r#"
            echo "${!name}" ${!PREFIX*} env
            if printenv; then builtin eval "$x"; fi
            export -p | sort; declare -r A=1
            unset "$name" B
            LC_ALL=C envsubst < template.txt
            case x in x) env;; esac
            set
            set -e
            export
        "#}),
        expected: [
            (IndirectExpansion, "${!name}"),
            (NamesWithPrefix("PREFIX".to_owned()), "${!PREFIX*}"),
            (VariableListing("printenv".to_owned()), "printenv"),
            (EvaluatedCode("eval".to_owned()), r#"eval "$x""#),
            (VariableListing("export".to_owned()), "export -p"),
            (UnsetOfAComputedName, r#"unset "$name" B"#),
            (CommandReadingVariablesByName("envsubst".to_owned()), "envsubst"),
            (VariableListing("env".to_owned()), "env"),
            (VariableListing("set".to_owned()), "set"),
            (VariableListing("export".to_owned()), "export"),
        ]
    );
}

#[test]
fn a_quoted_listing_flag_lists_the_variables() {
    use ComputedNameUse::VariableListing;
    similar_asserts::assert_eq!(
        actual: computed_name_uses_and_texts(indoc! {r#"
            export "-p" > saved.env
            declare '-p'
        "#}),
        expected: [
            (VariableListing("export".to_owned()), r#"export "-p""#),
            (VariableListing("declare".to_owned()), "declare '-p'"),
        ]
    );
}

#[test]
fn an_expanded_name_that_a_builtin_assigns_is_a_computed_name() {
    use ComputedNameUse::AssignmentToAComputedName;
    similar_asserts::assert_eq!(
        actual: computed_name_uses_and_texts(indoc! {r#"
            read -r "$key" <<< changed
            read -r -p "Enter $prompt: " NAME
            declare "$name"=1 B=2
            local msg="a b" count+=1
            printf -v "$target" '%s' x
            printf '%s\n' "$value"
            getopts "ab:" opt
            mapfile -t "$lines" < lines.txt
        "#}),
        expected: [
            (AssignmentToAComputedName("read".to_owned()), r#"read -r "$key""#),
            (AssignmentToAComputedName("declare".to_owned()), r#"declare "$name"=1 B=2"#),
            (AssignmentToAComputedName("printf".to_owned()), r#"printf -v "$target" '%s' x"#),
            (AssignmentToAComputedName("mapfile".to_owned()), r#"mapfile -t "$lines""#),
        ]
    );
}

#[test]
fn a_quoted_name_that_a_builtin_assigns_or_unsets_names_the_variable_in_another_form() {
    use ShellVariablePlaceKind::Assignment;
    use ShellVariablePlaceKind::NameInAnotherForm;
    similar_asserts::assert_eq!(
        actual: places_and_texts(indoc! {r#"
            unset HEA"D_REF"
            read -r HEA"D_REF" <<< changed
        "#}),
        expected: [
            (NameInAnotherForm, "HEAD_REF".to_owned(), r#"HEA"D_REF""#),
            (Assignment, "HEAD_REF".to_owned(), r#"HEA"D_REF""#),
        ]
    );
}

#[test]
fn a_listing_by_prefix_can_name_only_the_names_with_that_prefix() {
    let listing = ComputedNameUse::NamesWithPrefix("HEAD_".to_owned());
    similar_asserts::assert_eq!(
        actual: [listing.can_name("HEAD_REF"), listing.can_name("BASE_REF")],
        expected: [true, false]
    );
}

#[test]
fn a_script_with_a_syntax_error_yields_the_place_of_the_error() {
    let script = "if then\n";
    similar_asserts::assert_eq!(
        actual: read_run_script_variables(script, ShellDialect::Bash)
            .err()
            .map(|failure| failure_and_text(script, failure)),
        expected: Some(("ShellSyntaxError", "\n"))
    );
}

#[test]
fn a_posix_shell_script_reads_its_variables() {
    let script = "echo \"$A\"\n";
    similar_asserts::assert_eq!(
        actual: read_run_script_variables(script, ShellDialect::Sh)
            .unwrap_or_default()
            .places
            .into_iter()
            .map(|place| &script[place.byte_range])
            .collect::<Vec<_>>(),
        expected: ["A"]
    );
}

#[test]
fn a_command_word_is_found_after_quotes_redirections_and_keywords() {
    use ComputedNameUse::CommandReadingVariablesByName;
    use ComputedNameUse::UnsetOfAComputedName;
    similar_asserts::assert_eq!(
        actual: computed_name_uses_and_texts(indoc! {r#"
            'unset' "$key"
            >/dev/null unset "$key"
            time envsubst < template.txt
            env-check() { :; }; env-check
        "#}),
        expected: [
            (UnsetOfAComputedName, r#"'unset' "$key""#),
            (UnsetOfAComputedName, r#"unset "$key""#),
            (CommandReadingVariablesByName("envsubst".to_owned()), "envsubst"),
        ]
    );
}

#[test]
fn an_operand_after_a_redirection_or_with_an_expansion_inside_is_computed() {
    use ComputedNameUse::AssignmentToAComputedName;
    use ComputedNameUse::UnsetOfAComputedName;
    similar_asserts::assert_eq!(
        actual: computed_name_uses_and_texts(indoc! {r#"
            read -r 2>&- "$key" <<< changed
            unset 2>&1 "$key"
            unset HEAD_$suffix
        "#}),
        expected: [
            (AssignmentToAComputedName("read".to_owned()), r#"read -r 2>&- "$key""#),
            (UnsetOfAComputedName, r#"unset 2>&1 "$key""#),
            (UnsetOfAComputedName, "unset HEAD_$suffix"),
        ]
    );
}

#[test]
fn a_name_attached_to_its_option_is_assigned() {
    use ShellVariablePlaceKind::Assignment;
    similar_asserts::assert_eq!(
        actual: places_and_texts(indoc! {r#"
            printf -vHEAD_REF 1
            read -aBASE_REF <<< x
        "#}),
        expected: [
            (Assignment, "HEAD_REF".to_owned(), "HEAD_REF"),
            (Assignment, "BASE_REF".to_owned(), "BASE_REF"),
        ]
    );
}

#[test]
fn a_shell_that_runs_command_text_of_this_script_reads_names_from_it() {
    use ComputedNameUse::EvaluatedCode;
    similar_asserts::assert_eq!(
        actual: computed_name_uses_and_texts(indoc! {r#"
            bash -c 'echo "$NAME"'
            sudo sh -ec 'echo "$NAME"'
            nohup bash -c 'echo "$NAME"'
            bash script.sh
            echo bash
            bash -o pipefail -e script.sh 2> errors.log
            bash -e <<'EOF'
            echo "$NAME"
            EOF
            echo 'echo "$NAME"' | sh
        "#}),
        expected: [
            (EvaluatedCode("bash".to_owned()), r#"bash -c 'echo "$NAME"'"#),
            (EvaluatedCode("sh".to_owned()), r#"sh -ec 'echo "$NAME"'"#),
            (EvaluatedCode("nohup".to_owned()), r#"nohup bash -c 'echo "$NAME"'"#),
            (EvaluatedCode("bash".to_owned()), "bash -e"),
            (EvaluatedCode("sh".to_owned()), "sh"),
        ]
    );
}

#[test]
fn a_shell_behind_a_path_a_wrapper_operand_or_source_of_the_standard_input_runs_command_text() {
    use ComputedNameUse::EvaluatedCode;
    similar_asserts::assert_eq!(
        actual: computed_name_uses_and_texts(indoc! {r#"
            /bin/bash -c 'echo "$NAME"'
            timeout 1 echo bash
            nohup echo bash
            stdbuf -oL echo bash
            timeout -s KILL 5 sh -c 'echo "$NAME"'
            bash -s arg <<'EOF'
            echo "$NAME"
            EOF
            bash script.sh -c foo
            source /dev/stdin <<'EOF'
            echo "$NAME"
            EOF
            . ./settings.sh
            env -u HOME MODE=1 sh -c 'echo "$NAME"'
            env MODE=1 echo sh
        "#}),
        expected: [
            (
                EvaluatedCode("/bin/bash".to_owned()),
                r#"/bin/bash -c 'echo "$NAME"'"#
            ),
            (
                EvaluatedCode("timeout".to_owned()),
                r#"timeout -s KILL 5 sh -c 'echo "$NAME"'"#
            ),
            (EvaluatedCode("bash".to_owned()), "bash -s arg"),
            (EvaluatedCode("source".to_owned()), "source /dev/stdin"),
            (
                EvaluatedCode("env".to_owned()),
                r#"env -u HOME MODE=1 sh -c 'echo "$NAME"'"#
            ),
        ]
    );
}

#[test]
fn quoting_comments_and_here_document_delimiters_follow_bash() {
    use ShellVariablePlaceKind::NameInAnotherForm;
    use ShellVariablePlaceKind::Read;
    similar_asserts::assert_eq!(
        actual: places_and_texts(concat!(
            "trap 'echo \"$TRAPPED\"' EXIT\n",
            "echo x\\ #$ESCAPED\n",
            "echo \"$(printf '%s' '$LITERAL')\"\n",
            "echo \"${A#'$QUOTED'}\" \"${B#$UNQUOTED}\"\n",
            "cat <<''\n",
            "$EMPTY_DELIMITER\n",
            "\n",
            "echo \"$AFTER_EMPTY\"\n",
            "echo ${C:-\"}\"}; echo '$BRACE'\n",
            "echo ./HEAD_REF.txt\n",
        )),
        expected: [
            (NameInAnotherForm, "echo".to_owned(), r#"'echo "$TRAPPED"'"#),
            (Read, "TRAPPED".to_owned(), "TRAPPED"),
            (NameInAnotherForm, "EXIT".to_owned(), "EXIT"),
            (Read, "ESCAPED".to_owned(), "ESCAPED"),
            (NameInAnotherForm, "s".to_owned(), "'%s'"),
            (Read, "A".to_owned(), "A"),
            (Read, "B".to_owned(), "B"),
            (Read, "UNQUOTED".to_owned(), "UNQUOTED"),
            (Read, "AFTER_EMPTY".to_owned(), "AFTER_EMPTY"),
            (Read, "C".to_owned(), "C"),
        ]
    );
}

#[test]
fn a_here_document_without_its_closing_line_is_a_syntax_error() {
    let script = concat!(
        "cat <<$'\\x45OF'\n",
        "$HEX\n",
        "EOF\n",
        "echo \"$AFTER_HEX\"\n",
    );
    similar_asserts::assert_eq!(
        actual: read_run_script_variables(script, ShellDialect::Bash)
            .err()
            .map(|failure| failure_and_text(script, failure)),
        expected: Some((
            "ShellSyntaxError",
            concat!("$HEX\n", "EOF\n", "echo \"$AFTER_HEX\"\n")
        ))
    );
}

#[test]
fn a_line_continuation_inside_an_unquoted_here_document_delimiter_joins_the_delimiter() {
    use ShellVariablePlaceKind::Read;
    similar_asserts::assert_eq!(
        actual: places_and_texts(concat!(
            "cat <<EO\\\n",
            "F | cat\n",
            "$BODY\n",
            "EOF\n",
            "echo \"$AFTER\"\n",
        )),
        expected: [
            (Read, "BODY".to_owned(), "BODY"),
            (Read, "AFTER".to_owned(), "AFTER"),
        ]
    );
}

#[test]
fn a_script_past_the_limit_of_unclosed_opening_braces_fails_before_the_parse() {
    let at_the_limit = format!(
        "echo {} \"$NAME\"\n",
        "{".repeat(UNCLOSED_OPENING_BRACE_LIMIT)
    );
    similar_asserts::assert_eq!(
        actual: places_and_texts(&at_the_limit)
            .into_iter()
            .map(|(_, name, _)| name)
            .collect::<Vec<_>>(),
        expected: ["NAME"]
    );
    let braces = "{".repeat(50_000);
    let script = format!("echo {braces}\n");
    let started = Instant::now();
    let failure = read_run_script_variables(&script, ShellDialect::Bash).err();
    let elapsed = started.elapsed();
    similar_asserts::assert_eq!(
        actual: failure.map(|failure| {
            let start = failure.byte_range().start;
            (failure_and_text(&script, failure), start)
        }),
        expected: Some((
            ("UnclosedOpeningBracesPastTheLimit", "{"),
            "echo ".len() + UNCLOSED_OPENING_BRACE_LIMIT
        ))
    );
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
}
