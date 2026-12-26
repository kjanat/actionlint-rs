use actionlint_project_model::step_shells::ShellDialect;
use actionlint_run_script_reading::RunScriptReadingFailure;
use actionlint_run_script_reading::ShellCommand;
use actionlint_run_script_reading::ShellCommandInput;
use actionlint_run_script_reading::read_shell_commands;
use indoc::indoc;

/// The static text of each word, or its source text between `<` and `>`, and the names that the
/// command assigns.
fn commands_of(script: &str) -> Vec<(Vec<String>, Vec<String>)> {
    let words = |command: &ShellCommand| {
        command
            .words
            .iter()
            .map(|word| {
                word.static_text
                    .clone()
                    .unwrap_or_else(|| format!("<{}>", &script[word.byte_range.clone()]))
            })
            .collect()
    };
    let assigned_names = |command: &ShellCommand| {
        command
            .assignments
            .iter()
            .map(|assignment| assignment.name.clone())
            .collect()
    };
    read_shell_commands(script, ShellDialect::Bash)
        .unwrap()
        .iter()
        .map(|command| (words(command), assigned_names(command)))
        .collect()
}

fn command(words: &[&str], assigned_names: &[&str]) -> (Vec<String>, Vec<String>) {
    let owned = |texts: &[&str]| texts.iter().map(|text| (*text).to_owned()).collect();
    (owned(words), owned(assigned_names))
}

#[test]
fn commands_come_in_source_order_with_their_static_words_and_assignments() {
    let script = indoc! {r#"
            export GH_TOKEN="$TOKEN"
            VERSION=1
            GH_TOKEN=x gh pr "view" "$NUMBER" --repo ${{ github.repository }}
            if test -f x; then
              git push || echo "$(gh run list)"
            fi
            exec sudo npm publish
            $PROGRAM --flag
            export -p VERSION
            timeout -k 5 60 env -u X "A=$B" C=1 make test
            release() { git push; }
            env | xargs -n 1 $PROGRAM
        "#};
    similar_asserts::assert_eq!(
        actual: commands_of(script),
        expected: vec![
            command(&["export"], &["GH_TOKEN"]),
            command(&[], &["VERSION"]),
            command(
                &["gh", "pr", "view", "<\"$NUMBER\">", "--repo", "<${{ github.repository }}>"],
                &["GH_TOKEN"],
            ),
            command(&["test", "-f", "x"], &[]),
            command(&["git", "push"], &[]),
            command(&["echo", "<\"$(gh run list)\">"], &[]),
            command(&["gh", "run", "list"], &[]),
            command(&["npm", "publish"], &[]),
            command(&["<$PROGRAM>", "--flag"], &[]),
            command(&["export", "VERSION"], &[]),
            command(&["make", "test"], &["A", "C"]),
            command(&["git", "push"], &[]),
            command(&["env"], &[]),
            command(&["xargs", "-n", "1", "<$PROGRAM>"], &[]),
        ]
    );
}

#[test]
fn a_command_reads_the_pipe_or_the_here_string_that_reaches_it() {
    let inputs = |script: &'static str| -> Vec<(&str, Option<(&str, &str)>)> {
        read_shell_commands(script, ShellDialect::Bash)
            .unwrap()
            .into_iter()
            .map(|command| {
                let input = command.standard_input.map(|input| match input {
                    ShellCommandInput::Pipe {
                        byte_range_of_the_printing_command,
                    } => ("pipe", &script[byte_range_of_the_printing_command]),
                    ShellCommandInput::HereString { byte_range } => {
                        ("here-string", &script[byte_range])
                    }
                });
                (&script[command.byte_range], input)
            })
            .collect()
    };
    for (script, expected) in [
        (
            "a x | sudo b | X=1 c",
            vec![
                ("a x", None),
                ("sudo b", Some(("pipe", "a x"))),
                ("X=1 c", Some(("pipe", "sudo b"))),
            ],
        ),
        (
            r#"a "$(b x)" <<< "$X""#,
            vec![
                (r#"a "$(b x)""#, Some(("here-string", r#""$X""#))),
                ("b x", None),
            ],
        ),
        ("a < file > output", vec![("a", None)]),
        (
            r#"a | b <<< "$X""#,
            vec![("a", None), ("b", Some(("here-string", r#""$X""#)))],
        ),
    ] {
        similar_asserts::assert_eq!(actual: inputs(script), expected: expected, "{script}");
    }
}

#[test]
fn sudo_or_an_option_of_a_wrapper_can_change_the_environment_of_the_program() {
    for (script, expected) in [
        ("gh issue create --web", false),
        ("GH_TOKEN=x timeout 60 gh issue create", false),
        ("env GH_TOKEN=x gh issue create", false),
        ("env -u GH_TOKEN gh issue create", true),
        ("timeout 60 env --chdir=other gh issue create", true),
        ("sudo gh issue create", true),
    ] {
        let changes: Vec<bool> = read_shell_commands(script, ShellDialect::Bash)
            .unwrap()
            .iter()
            .map(|command| command.a_wrapper_can_change_the_environment)
            .collect();
        similar_asserts::assert_eq!(actual: changes, expected: [expected], "{script}");
    }
}

#[test]
fn a_script_that_fails_to_parse_has_no_commands() {
    let script = "if true; then\n";
    similar_asserts::assert_eq!(
        actual: read_shell_commands(script, ShellDialect::Bash).map_err(|failure| match failure {
            RunScriptReadingFailure::ShellSyntaxError { byte_range, .. }
            | RunScriptReadingFailure::UnclosedOpeningBracesPastTheLimit { byte_range } => {
                &script[byte_range]
            }
        }),
        expected: Err("\n")
    );
}
