mod script_languages;
mod shell_command_options;
mod shell_dialect;
mod shell_invocation;
mod shell_variable_name;

pub use crate::script_languages::{
    BUILTIN_SHELL_LANGUAGES, CustomShell, CustomShells, InvalidScriptLanguage,
    LANGUAGES_WITH_SHELL_COMMAND_OPTIONS, ScriptLanguage, ShellCommandOptionProblem, ShellLanguage,
    normalized_shell_command, shell_command_option, shell_language,
};
pub use crate::shell_command_options::{
    ShellCommandOptions, ShellOptionGroup, ShellOptionSetting, ShellOptionState,
};
pub use crate::shell_dialect::ShellDialect;
pub use crate::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInputOtherThanTheScriptFile, ShellInvocation, UndeterminedShellArguments,
    UnsupportedShellInvocation, analyze_shell_invocation, sh_family_dialect,
    shell_interpreter_name,
};
pub use crate::shell_variable_name::{InvalidShellVariableName, ShellVariableName};
