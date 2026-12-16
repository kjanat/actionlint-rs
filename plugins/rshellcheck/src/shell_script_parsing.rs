use actionlint_plugin_sdk::types::ShellDialect;
use rshellcheck_core::ast::Token;
use rshellcheck_core::interface::PositionMap;
use rshellcheck_core::parser::parse_script_with;
use rshellcheck_core::{Severity, Shell};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellScriptFailsToParse {
    pub(crate) parser_message: String,
}

pub(crate) fn parsed_shell_script(
    text: &str,
    shell: Shell,
) -> Result<(Token, PositionMap), ShellScriptFailsToParse> {
    let parsed = parse_script_with("", text, true, Some(shell));
    let error = parsed
        .notes
        .iter()
        .find(|note| note.severity == Severity::ErrorC);
    match (error, parsed.root) {
        (None, Some(root)) => Ok((root, parsed.positions)),
        (Some(note), _) => Err(ShellScriptFailsToParse {
            parser_message: note.message.clone(),
        }),
        (None, None) => Err(ShellScriptFailsToParse {
            parser_message: "the parser returned no script".to_owned(),
        }),
    }
}

pub(crate) fn shell_of(dialect: ShellDialect) -> Shell {
    match dialect {
        ShellDialect::Bash => Shell::Bash,
        ShellDialect::Sh => Shell::Sh,
    }
}
