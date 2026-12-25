use actionlint_project_model::step_shells::ShellDialect;
use actionlint_run_script_reading::{
    RunScriptReadingFailure, ShellCommand, ShellCommands, read_shell_commands,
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
