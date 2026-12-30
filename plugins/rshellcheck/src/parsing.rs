use actionlint_sdk::types::ShellDialect;
use rshellcheck_core::CheckSpec;
use rshellcheck_core::ParsedScript;
use rshellcheck_core::Shell;
use rshellcheck_core::ast::Token;
use rshellcheck_core::interface::PositionMap;

use crate::shell_syntax_error::ShellSyntaxError;
use crate::shell_syntax_error::shell_syntax_error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellScriptFailsToParse {
    pub(crate) syntax_error: Option<ShellSyntaxError>,
}

/// The finding for a script that ShellCheck's parser reads and bash refuses.
pub(crate) const REFUSED_BY_BASH: i64 = 9003;

impl ShellScriptFailsToParse {
    /// `None` where the checks can run. That includes a script with an error that the shell reads
    /// past.
    pub(crate) fn of(parsed: &ParsedScript<'_>, text: &str, shell: Shell) -> Option<Self> {
        let checks_can_run = parsed.output().root.is_some()
            && parsed
                .syntax_error()
                .is_none_or(|error| !error.stops_the_shell);
        (!checks_can_run).then(|| Self {
            syntax_error: syntax_error_in(parsed, text, shell),
        })
    }
}

/// `None` also where bash refuses one command and goes on with the next line. The checks report
/// that refusal.
pub(crate) fn syntax_error_in(
    parsed: &ParsedScript<'_>,
    text: &str,
    shell: Shell,
) -> Option<ShellSyntaxError> {
    parsed
        .syntax_error()
        .filter(|error| error.code != REFUSED_BY_BASH || error.stops_the_shell)
        .map(|error| shell_syntax_error(text, shell, error))
}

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
    if let Some(failure) = ShellScriptFailsToParse::of(&parsed, text, shell) {
        return Err(failure);
    }
    let output = parsed.output();
    let root = output
        .root
        .clone()
        .ok_or(ShellScriptFailsToParse { syntax_error: None })?;
    Ok((root, output.positions.clone()))
}

pub(crate) fn shell_of(dialect: ShellDialect) -> Shell {
    match dialect {
        ShellDialect::Bash => Shell::Bash,
        ShellDialect::Sh => Shell::Sh,
    }
}
