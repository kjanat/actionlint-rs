use std::ops::Range;

use actionlint_plugin_sdk::DiagnosticWording;
use rshellcheck_core::Severity;
use rshellcheck_core::Shell;
use rshellcheck_core::SyntaxError;
use rshellcheck_core::syntax_error::Construct;
use rshellcheck_core::syntax_error::ErrorKind;

use crate::shell_script_parsing::REFUSED_BY_BASH;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellSyntaxError {
    pub(crate) byte_range: Range<usize>,
    pub(crate) code: i64,
    pub(crate) severity: Severity,
    pub(crate) statement: String,
    pub(crate) help: Option<String>,
}

/// `None` for a script that the shell reads and ShellCheck's parser doesn't.
pub(crate) fn shell_syntax_error(
    text: &str,
    shell: Shell,
    error: &SyntaxError,
) -> Option<ShellSyntaxError> {
    if error.kind == ErrorKind::UnreadableTest && !error.stops_the_shell {
        return None;
    }
    let wording = wording_of(text, error);
    let statement = if error.stops_the_shell && !matches!(error.kind, ErrorKind::Explained { .. }) {
        let shell = if shell == Shell::Sh { "sh" } else { "bash" };
        format!("{}, {shell} stops here", wording.statement())
    } else {
        wording.statement().to_owned()
    };
    Some(ShellSyntaxError {
        byte_range: place_of(error),
        code: error.code,
        severity: if only_warns(error) {
            Severity::WarningC
        } else {
            Severity::ErrorC
        },
        statement,
        help: wording.help().map(str::to_owned),
    })
}

/// The shell runs these scripts, with a warning or without a word.
fn only_warns(error: &SyntaxError) -> bool {
    !error.stops_the_shell
        && matches!(
            error.kind,
            ErrorKind::UnterminatedHereDocument { .. }
                | ErrorKind::UnreadableDirective
                | ErrorKind::DirectiveWithoutCommand
        )
}

fn place_of(error: &SyntaxError) -> Range<usize> {
    if let ErrorKind::UnterminatedHereDocument {
        near_miss: Some(line),
        ..
    } = &error.kind
    {
        line.clone()
    } else {
        error.byte_range.clone()
    }
}

fn wording_of(text: &str, error: &SyntaxError) -> DiagnosticWording {
    let blamed = &text[error.byte_range.clone()];
    match &error.kind {
        ErrorKind::Unclosed { opening: "[", .. } if error.code == REFUSED_BY_BASH => {
            DiagnosticWording::stating("this \"[\" starts an array index that has no closing \"]\"")
        }
        ErrorKind::Unexpected { text }
            if error.code == REFUSED_BY_BASH && text.starts_with('-') =>
        {
            DiagnosticWording::stating(format!("\"{text}\" isn't an operator in \"[[\""))
        }
        ErrorKind::Unclosed { opening, closing } => unclosed(text, error, opening, closing),
        ErrorKind::Unopened { closing, openings } if closing.starts_with(';') => {
            DiagnosticWording::stating(format!(
                "\"{closing}\" only ends a branch of a {}",
                alternatives(openings)
            ))
        }
        ErrorKind::Unopened { closing, openings } => DiagnosticWording::stating(format!(
            "this \"{closing}\" has no {} before it",
            alternatives(openings)
        )),
        ErrorKind::Missing { expected: ";;" } => {
            DiagnosticWording::stating("the \"case\" branch before this one has no \";;\"")
        }
        ErrorKind::Missing { expected: ")" } => {
            DiagnosticWording::stating("this branch of the \"case\" has no \")\" after its pattern")
                .with_help("end the branch before it with \";;\" after its last command")
        }
        ErrorKind::Missing { expected: "{" } => {
            DiagnosticWording::stating("this function has no \"{\" before its body")
        }
        ErrorKind::Missing { expected } => {
            DiagnosticWording::stating(format!("this \"{blamed}\" has no \"{expected}\""))
        }
        ErrorKind::EmptyBody { opening } => {
            DiagnosticWording::stating(format!("\"{opening}\" has no command after it"))
                .with_help("write \"true\" where nothing should run")
        }
        ErrorKind::MissingCommand { operator } => {
            DiagnosticWording::stating(format!("\"{operator}\" has no command after it"))
        }
        ErrorKind::MissingRedirectionTarget { operator } => {
            let target = if operator.starts_with("<<") {
                "word"
            } else {
                "file name"
            };
            DiagnosticWording::stating(format!("\"{operator}\" has no {target} after it"))
        }
        ErrorKind::LeadingOperator { operator } => {
            DiagnosticWording::stating(format!("a line can't start with \"{operator}\""))
                .with_help(format!("put \"{operator}\" at the end of the line before"))
        }
        ErrorKind::ElseIf => {
            DiagnosticWording::stating("\"else if\" starts a second \"if\" that has no \"fi\"")
                .with_help("write \"elif\"")
        }
        ErrorKind::UnterminatedHereDocument {
            end_token,
            near_miss,
        } => unterminated_here_document(end_token, near_miss.is_some()),
        ErrorKind::UnreadableDirective => DiagnosticWording::stating(
            "ShellCheck can't read this directive, so it checks nothing in this script",
        ),
        ErrorKind::DirectiveWithoutCommand => DiagnosticWording::stating(
            "no command follows this directive, so ShellCheck checks nothing in this script",
        )
        .with_help("put the directive on the line above a command"),
        ErrorKind::UnreadableTest => {
            DiagnosticWording::stating(format!("this \"{blamed}\" holds no valid test"))
        }
        ErrorKind::Explained { message } => DiagnosticWording::stating(message.clone()),
        ErrorKind::Unexpected { text } if text == "(" => {
            DiagnosticWording::stating("\"(\" isn't valid here")
                .with_help("quote it to use it as text")
        }
        ErrorKind::Unexpected { text } => {
            DiagnosticWording::stating(format!("\"{text}\" isn't valid{}", place_in(error)))
        }
        ErrorKind::Incomplete | _ => {
            DiagnosticWording::stating(format!("this \"{blamed}\" isn't complete"))
        }
    }
}

fn unclosed(text: &str, error: &SyntaxError, opening: &str, closing: &str) -> DiagnosticWording {
    let start = error.byte_range.start;
    let after = &text[error.byte_range.end..];
    match opening {
        "\"" => DiagnosticWording::stating("this double quote is never closed"),
        "`" => DiagnosticWording::stating("this backtick is never closed"),
        "'" => {
            let wording = DiagnosticWording::stating("this single quote is never closed");
            let is_an_apostrophe = text[..start].ends_with(char::is_alphabetic)
                && after.starts_with(char::is_alphabetic);
            if is_an_apostrophe {
                wording.with_help("put the text in double quotes to write an apostrophe")
            } else {
                wording
            }
        }
        "[" => {
            DiagnosticWording::stating("this \"[\" has no closing \"]\", so the test always fails")
        }
        "if" | "do" | "case" => {
            DiagnosticWording::stating(format!("this \"{opening}\" has no \"{closing}\""))
        }
        _ => {
            let wording = DiagnosticWording::stating(format!(
                "this \"{opening}\" has no closing \"{closing}\""
            ));
            if opening == "{" && after.lines().any(|line| line.ends_with(" }")) {
                wording.with_help("a \"}\" ends the group only after a \";\" or a new line")
            } else {
                wording
            }
        }
    }
}

fn unterminated_here_document(end_token: &str, has_a_near_miss: bool) -> DiagnosticWording {
    if has_a_near_miss {
        DiagnosticWording::stating(
            "this line doesn't end the here document, the rest of the script becomes its text",
        )
        .with_help(format!(
            "write \"{end_token}\" alone on its line, without spaces around it"
        ))
    } else {
        DiagnosticWording::stating(
            "no line ends this here document, the rest of the script becomes its text",
        )
        .with_help(format!("add a line that holds only \"{end_token}\""))
    }
}

fn alternatives(openings: &[&str]) -> String {
    let quoted: Vec<String> = openings
        .iter()
        .map(|opening| format!("\"{opening}\""))
        .collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{} or {last}", others.join(", ")),
        None => String::new(),
    }
}

fn place_in(error: &SyntaxError) -> String {
    let innermost = error
        .open_constructs
        .last()
        .and_then(|open| name_of(open.construct));
    innermost.map_or_else(|| " here".to_owned(), |name| format!(" in this {name}"))
}

fn name_of(construct: Construct) -> Option<&'static str> {
    const NAMES: [(Construct, &str); 11] = [
        (Construct::ForLoop, "\"for\""),
        (Construct::SelectLoop, "\"select\""),
        (Construct::WhileLoop, "\"while\""),
        (Construct::UntilLoop, "\"until\""),
        (Construct::IfExpression, "\"if\""),
        (Construct::CaseExpression, "\"case\""),
        (Construct::CaseItem, "\"case\""),
        (Construct::ArithmeticExpansion, "arithmetic expression"),
        (Construct::ArithmeticCommand, "arithmetic expression"),
        (Construct::ParameterExpansion, "parameter expansion"),
        (Construct::ArrayAssignment, "array"),
    ];
    NAMES
        .iter()
        .find_map(|(named, name)| (*named == construct).then_some(*name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_script_parsing::parsed_shell_script;

    /// Scripts apart by a line `---`. A script line starts with two spaces, and a line that starts
    /// with `>` describes the error in the line above it.
    const SCRIPTS_WITH_THEIR_ERRORS: &str =
        include_str!("testdata/scripts_with_their_syntax_errors.txt");

    fn syntax_error_in(script: &str, shell: Shell) -> Option<ShellSyntaxError> {
        parsed_shell_script(script, shell)
            .err()
            .and_then(|failure| failure.syntax_error)
    }

    fn description_of(error: &ShellSyntaxError, line_start: usize) -> String {
        let severity = if error.severity == Severity::ErrorC {
            "error"
        } else {
            "warning"
        };
        let mut description = format!(
            "> {}{} {severity}: {}\n",
            " ".repeat(error.byte_range.start - line_start),
            "^".repeat(error.byte_range.len()),
            error.statement
        );
        if let Some(help) = &error.help {
            description.push_str(&format!("> help: {help}\n"));
        }
        description
    }

    fn with_its_error(script: &str) -> String {
        let error = syntax_error_in(script, Shell::Bash);
        let mut shown = String::new();
        let mut line_start = 0;
        for line in script.split_inclusive('\n') {
            shown.push_str("  ");
            shown.push_str(line);
            let line_end = line_start + line.len();
            if let Some(error) = &error
                && (line_start..line_end).contains(&error.byte_range.start)
            {
                shown.push_str(&description_of(error, line_start));
            }
            line_start = line_end;
        }
        if error.is_none() {
            shown.push_str("> no error\n");
        }
        shown
    }

    #[test]
    fn a_syntax_error_names_the_opening_or_the_token_that_breaks_the_script() {
        let actual: Vec<String> = SCRIPTS_WITH_THEIR_ERRORS
            .split("---\n")
            .map(|described_script| {
                let script: String = described_script
                    .split_inclusive('\n')
                    .filter_map(|line| line.strip_prefix("  "))
                    .collect();
                with_its_error(&script)
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: actual.join("---\n"),
            expected: SCRIPTS_WITH_THEIR_ERRORS
        );
    }

    #[test]
    fn a_script_for_sh_names_sh() {
        similar_asserts::assert_eq!(
            actual: syntax_error_in("echo a; fi", Shell::Sh).map(|error| error.statement),
            expected: Some("this \"fi\" has no \"if\" before it, sh stops here".to_owned())
        );
    }
}
