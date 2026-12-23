use actionlint_plugin_sdk::types::ShellDialect;
use rshellcheck_core::Shell;
use rshellcheck_core::ast::Token;
use rshellcheck_core::interface::PositionMap;
use rshellcheck_core::parser::parse_script_with;

use crate::shell_syntax_error::{ShellSyntaxError, shell_syntax_error, stops_the_parser};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellScriptFailsToParse {
    pub(crate) syntax_error: Option<ShellSyntaxError>,
}

pub(crate) fn parsed_shell_script(
    text: &str,
    shell: Shell,
) -> Result<(Token, PositionMap), ShellScriptFailsToParse> {
    let parsed = parse_script_with("", text, true, Some(shell));
    match parsed.root {
        Some(root) if !parsed.notes.iter().any(stops_the_parser) => Ok((root, parsed.positions)),
        _ => Err(ShellScriptFailsToParse {
            syntax_error: shell_syntax_error(text, shell, &parsed.notes),
        }),
    }
}

pub(crate) fn shell_of(dialect: ShellDialect) -> Shell {
    match dialect {
        ShellDialect::Bash => Shell::Bash,
        ShellDialect::Sh => Shell::Sh,
    }
}
