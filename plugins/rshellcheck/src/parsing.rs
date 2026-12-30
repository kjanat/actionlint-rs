use actionlint_sdk::types::ShellDialect;
use rshellcheck_core::CheckSpec;
use rshellcheck_core::ParsedScript;
use rshellcheck_core::Shell;
use rshellcheck_core::ast::Token;
use rshellcheck_core::interface::PositionMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellScriptFailsToParse;

pub(crate) const UNPARSED_SCRIPT: &str = "cannot check a run script that ShellCheck can't read";

pub(crate) fn parsed_shell_script(
    text: &str,
    shell: Shell,
) -> Result<(Token, PositionMap), ShellScriptFailsToParse> {
    let spec = CheckSpec {
        script: text.to_owned(),
        shell_type_override: Some(shell),
        ..CheckSpec::default()
    };
    let parsed = ParsedScript::parse(&spec);
    let output = parsed.output();
    let root = output.root.clone().ok_or(ShellScriptFailsToParse)?;
    Ok((root, output.positions.clone()))
}

pub(crate) fn shell_of(dialect: ShellDialect) -> Shell {
    match dialect {
        ShellDialect::Bash => Shell::Bash,
        ShellDialect::Sh => Shell::Sh,
    }
}
