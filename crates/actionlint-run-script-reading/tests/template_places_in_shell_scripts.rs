use actionlint_project_model::step_shells::ShellDialect;
use actionlint_run_script_reading::CommandPrintingItsArguments;
use actionlint_run_script_reading::QuotingAroundTemplate;
use actionlint_run_script_reading::TemplatePlaceInShellScript;
use actionlint_run_script_reading::read_template_places_in_shell_script;
use indoc::indoc;

const ECHO_ARGUMENT: TemplatePlaceInShellScript =
    TemplatePlaceInShellScript::DataArgumentOf(CommandPrintingItsArguments::Echo);
const PRINTF_ARGUMENT: TemplatePlaceInShellScript =
    TemplatePlaceInShellScript::DataArgumentOf(CommandPrintingItsArguments::Printf);
const OUTSIDE: TemplatePlaceInShellScript =
    TemplatePlaceInShellScript::OutsideEveryKnownDataArgument;

fn places(script: &str, dialect: ShellDialect) -> Vec<(&str, TemplatePlaceInShellScript)> {
    read_template_places_in_shell_script(script, dialect)
        .into_iter()
        .map(|template| (&script[template.template_byte_range], template.place))
        .collect()
}

/// The cases follow `TestScalarScriptPositions` of the Go implementation.
///
/// - [`script_positions_test.go`, line 12][go-cases]
///
/// [go-cases]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/script_positions_test.go#L12
#[test]
fn a_template_is_a_data_argument_only_inside_a_plain_argument_of_echo_or_printf() {
    let template = "${{ inputs.count }}";
    for (script, dialect, expected) in [
        (
            "echo ${{ inputs.count }}",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        (
            "printf '%s\\n' '${{ inputs.count }}'",
            ShellDialect::Sh,
            PRINTF_ARGUMENT,
        ),
        (
            "printf ${{ inputs.count }}",
            ShellDialect::Bash,
            PRINTF_ARGUMENT,
        ),
        (
            "echo \"${{ inputs.count }}\"",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        (
            "echo 'é' '${{ inputs.count }}'",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        (
            "echo '${{ inputs.count }}'>out",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        (
            "echo \"${{ inputs.count }}\">out",
            ShellDialect::Sh,
            ECHO_ARGUMENT,
        ),
        (
            "echo ${{ inputs.count }} >out",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        (
            "echo \"${{ inputs.count }}>out\"",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        (
            "echo '>${{ inputs.count }}'",
            ShellDialect::Sh,
            ECHO_ARGUMENT,
        ),
        (
            "echo x${{ inputs.count }}>out",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        (
            "echo _${{ inputs.count }}>out",
            ShellDialect::Sh,
            ECHO_ARGUMENT,
        ),
        (
            "echo \"$(echo ${{ inputs.count }})\"",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        (
            "if true; then echo ${{ inputs.count }}; fi",
            ShellDialect::Bash,
            ECHO_ARGUMENT,
        ),
        ("${{ inputs.count }} --version", ShellDialect::Bash, OUTSIDE),
        (
            "echo hello; ${{ inputs.count }}",
            ShellDialect::Bash,
            OUTSIDE,
        ),
        ("echo >${{ inputs.count }}", ShellDialect::Bash, OUTSIDE),
        ("echo ${{ inputs.count }}>out", ShellDialect::Bash, OUTSIDE),
        ("echo ${{ inputs.count }}<in", ShellDialect::Sh, OUTSIDE),
        ("echo ${{ inputs.count }}>>out", ShellDialect::Bash, OUTSIDE),
        ("echo ${{ inputs.count }}>&1", ShellDialect::Sh, OUTSIDE),
        ("echo 2${{ inputs.count }}>out", ShellDialect::Bash, OUTSIDE),
        (
            "echo {${{ inputs.count }}}>out",
            ShellDialect::Bash,
            OUTSIDE,
        ),
        (
            "VALUE=${{ inputs.count }} echo hello",
            ShellDialect::Bash,
            OUTSIDE,
        ),
        ("echo $((${{ inputs.count }}))", ShellDialect::Bash, OUTSIDE),
        (
            "echo $'\\x${{ inputs.count }}'",
            ShellDialect::Bash,
            OUTSIDE,
        ),
        ("echo $\"${{ inputs.count }}\"", ShellDialect::Bash, OUTSIDE),
        (
            "echo ${VALUE${{ inputs.count }}}",
            ShellDialect::Bash,
            OUTSIDE,
        ),
        (
            "echo \"$VALUE${{ inputs.count }}\"",
            ShellDialect::Bash,
            OUTSIDE,
        ),
        ("eval '${{ inputs.count }}'", ShellDialect::Bash, OUTSIDE),
        ("sh -c '${{ inputs.count }}'", ShellDialect::Bash, OUTSIDE),
        ("command ${{ inputs.count }}", ShellDialect::Bash, OUTSIDE),
        (
            "arbitrary --flag '${{ inputs.count }}'",
            ShellDialect::Bash,
            OUTSIDE,
        ),
        ("echo '${{ inputs.count }}", ShellDialect::Bash, OUTSIDE),
    ] {
        similar_asserts::assert_eq!(
            actual: places(script, dialect),
            expected: vec![(template, expected)],
            "{script}"
        );
    }
}

#[test]
fn a_template_in_two_arguments_has_a_place_in_each() {
    similar_asserts::assert_eq!(
        actual: places("echo ${{ a }} ${{ b }}>out", ShellDialect::Bash),
        expected: vec![("${{ a }}", ECHO_ARGUMENT), ("${{ b }}", OUTSIDE)],
    );
}

#[test]
fn a_template_in_a_here_document_is_outside_every_data_argument() {
    let script = indoc! {r#"
        cat <<EOF
        ${{ inputs.count }}
        EOF
    "#};
    similar_asserts::assert_eq!(
        actual: places(script, ShellDialect::Bash),
        expected: vec![("${{ inputs.count }}", OUTSIDE)],
    );
}

#[test]
fn an_echo_that_the_script_declares_as_a_function_has_no_data_arguments() {
    let script = indoc! {r#"
        echo() { eval "$1"; }
        echo '${{ inputs.count }}'
    "#};
    similar_asserts::assert_eq!(
        actual: places(script, ShellDialect::Bash),
        expected: vec![("${{ inputs.count }}", OUTSIDE)],
    );
}

#[test]
fn the_quotes_directly_around_a_template_are_known() {
    let here_document = indoc! {r#"
        cat <<EOF
        ${{ inputs.count }}
        EOF
    "#};
    for (script, expected) in [
        (
            "deploy ${{ inputs.count }}",
            QuotingAroundTemplate::Unquoted,
        ),
        (
            "deploy '${{ inputs.count }}'",
            QuotingAroundTemplate::SingleQuotes,
        ),
        (
            "deploy \"${{ inputs.count }}\"",
            QuotingAroundTemplate::DoubleQuotes,
        ),
        (
            "echo \"$(deploy ${{ inputs.count }})\"",
            QuotingAroundTemplate::Unquoted,
        ),
        (
            "echo $((${{ inputs.count }}))",
            QuotingAroundTemplate::Other,
        ),
        (here_document, QuotingAroundTemplate::Other),
        ("deploy '${{ inputs.count }}", QuotingAroundTemplate::Other),
    ] {
        similar_asserts::assert_eq!(
            actual: read_template_places_in_shell_script(script, ShellDialect::Bash)
                .into_iter()
                .map(|template| template.quoting)
                .collect::<Vec<_>>(),
            expected: [expected],
            "{script}"
        );
    }
}
