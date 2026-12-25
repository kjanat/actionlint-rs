use actionlint_project_model::step_shells::ShellDialect;
use actionlint_run_script_reading::{
    RunScriptReadingFailure, ShellCommand, ShellCommandInput, ShellCommands, read_shell_commands,
};
use indoc::indoc;

/// The static text of each word, or its source text between `<` and `>`, and the names that the
/// command assigns.
fn commands_of(script: &str, read: &ShellCommands) -> Vec<(Vec<String>, Vec<String>)> {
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
    read.commands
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
            env | xargs -n 1 $PROGRAM
        "#};
    let read = read_shell_commands(script, ShellDialect::Bash).unwrap();
    similar_asserts::assert_eq!(
        actual: commands_of(script, &read),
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
            command(&["env"], &[]),
            command(&["xargs", "-n", "1", "<$PROGRAM>"], &[]),
        ]
    );
}

#[test]
fn the_functions_of_a_script_have_names_and_their_commands_are_listed() {
    let script = indoc! {r#"
        release() { git push; }
        release
    "#};
    let read = read_shell_commands(script, ShellDialect::Bash).unwrap();
    similar_asserts::assert_eq!(
        actual: commands_of(script, &read),
        expected: vec![command(&["git", "push"], &[]), command(&["release"], &[])]
    );
    similar_asserts::assert_eq!(
        actual: read.function_names.into_iter().collect::<Vec<_>>(),
        expected: ["release"]
    );
}

type InputKindAndText<'script> = (&'static str, &'script str);

/// The text of each command with the texts of its inputs and its output files.
fn inputs_and_output_files(script: &str) -> Vec<(&str, Vec<InputKindAndText<'_>>, Vec<&str>)> {
    read_shell_commands(script, ShellDialect::Bash)
        .unwrap()
        .commands
        .into_iter()
        .map(|command| {
            let inputs = command
                .standard_input
                .into_iter()
                .map(|input| match input {
                    ShellCommandInput::Pipe {
                        byte_range_of_the_printing_commands,
                    } => ("pipe", &script[byte_range_of_the_printing_commands]),
                    ShellCommandInput::Text {
                        byte_range,
                        expands_variables: true,
                    } => ("text", &script[byte_range]),
                    ShellCommandInput::Text {
                        byte_range,
                        expands_variables: false,
                    } => ("quoted text", &script[byte_range]),
                    ShellCommandInput::File(file) => ("file", &script[file.byte_range]),
                })
                .collect();
            let output_files = command
                .output_files
                .into_iter()
                .map(|file| &script[file.byte_range])
                .collect();
            (&script[command.byte_range], inputs, output_files)
        })
        .collect()
}

#[test]
fn a_command_reads_the_pipe_and_the_redirections_that_reach_it() {
    for (script, expected) in [
        (
            "a x | b | c",
            vec![
                ("a x", vec![], vec![]),
                ("b", vec![("pipe", "a x")], vec![]),
                ("c", vec![("pipe", "b")], vec![]),
            ],
        ),
        (
            "if a | b; then x; fi | { c; d; }",
            vec![
                ("a", vec![], vec![]),
                ("b", vec![("pipe", "a")], vec![]),
                ("x", vec![], vec![]),
                ("c", vec![("pipe", "if a | b; then x; fi")], vec![]),
                ("d", vec![("pipe", "if a | b; then x; fi")], vec![]),
            ],
        ),
        (
            r#"a "$(b x)" > "$FILE" 2> log"#,
            vec![
                (r#"a "$(b x)""#, vec![], vec![r#""$FILE""#]),
                ("b x", vec![], vec![]),
            ],
        ),
        (
            "{ a; b >> ${{ env.x }}; } > c",
            vec![
                ("a", vec![], vec!["c"]),
                ("b", vec![], vec!["${{ env.x }}", "c"]),
            ],
        ),
        (
            r#"a < file; b <<< "$X"; c &> d"#,
            vec![
                ("a", vec![("file", "file")], vec![]),
                ("b", vec![("text", r#""$X""#)], vec![]),
                ("c", vec![], vec!["d"]),
            ],
        ),
        (
            "for x in $Y z; do a; done",
            vec![("$Y z", vec![], vec![]), ("a", vec![], vec![])],
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: inputs_and_output_files(script),
            expected: expected,
            "{script}"
        );
    }
}

#[test]
fn a_here_document_keeps_its_variables_only_behind_a_quoted_delimiter() {
    let script = indoc! {r#"
        a <<EOF > file
        $X
        EOF
        b <<'EOF' | c
        $X
        EOF
    "#};
    similar_asserts::assert_eq!(
        actual: inputs_and_output_files(script),
        expected: vec![
            ("a", vec![("text", "$X\n")], vec!["file"]),
            ("b", vec![("quoted text", "$X\n")], vec![]),
            ("c", vec![("pipe", "b <<'EOF'")], vec![]),
        ]
    );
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
