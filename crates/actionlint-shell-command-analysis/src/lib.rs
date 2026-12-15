mod script_languages;
mod shell_dialect;
mod shell_invocation;
mod shell_options_at_start;
mod shell_variable_name;

pub use crate::script_languages::{
    BUILTIN_SHELL_LANGUAGES, CustomShell, CustomShells, InvalidScriptLanguage,
    LANGUAGES_WITH_SHELL_OPTIONS, ScriptLanguage, ShellLanguage, ShellOptionProblem,
    normalized_shell_command, shell_language, shell_option_setting,
};
pub use crate::shell_dialect::ShellDialect;
pub use crate::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInputOtherThanTheScriptFile, ShellInvocation, UndeterminedShellArguments,
    UnsupportedShellInvocation, analyze_shell_invocation, sh_family_dialect,
    shell_interpreter_name,
};
pub use crate::shell_options_at_start::{
    ShellOptionGroup, ShellOptionSetting, ShellOptionState, ShellOptionsAtStart,
};
pub use crate::shell_variable_name::{InvalidShellVariableName, ShellVariableName};
