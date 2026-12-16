use actionlint_plugin_sdk::types::ShellDialect;
use rshellcheck_core::ast::Token;
use rshellcheck_core::interface::PositionMap;
use rshellcheck_core::parser::parse_script_with;
use rshellcheck_core::{Severity, Shell};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShellScriptFailsToParse;

pub(crate) fn parsed_shell_script(
    text: &str,
    shell: Shell,
) -> Result<(Token, PositionMap), ShellScriptFailsToParse> {
    let parsed = parse_script_with("", text, true, Some(shell));
    if parsed
        .notes
        .iter()
        .any(|note| note.severity == Severity::ErrorC)
    {
        return Err(ShellScriptFailsToParse);
    }
    let root = parsed.root.ok_or(ShellScriptFailsToParse)?;
    Ok((root, parsed.positions))
}

pub(crate) fn shell_of(dialect: ShellDialect) -> Shell {
    match dialect {
        ShellDialect::Bash => Shell::Bash,
        ShellDialect::Sh => Shell::Sh,
    }
}
