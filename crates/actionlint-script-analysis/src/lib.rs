mod script_languages;
mod shell_dialect;
mod shell_invocation;
mod shell_startup;
mod shell_variable_name;
mod template_values;

pub use crate::script_languages::{
    BUILTIN_SHELL_LANGUAGES, CustomShell, CustomShells, InvalidScriptLanguage,
    LANGUAGES_WITH_STARTUP_OPTIONS, ScriptLanguage, ShellLanguage, StartupOptionProblem,
    normalized_shell_command, shell_language, startup_option,
};
pub use crate::shell_dialect::ShellDialect;
pub use crate::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInputOtherThanTheScriptFile, ShellInvocation, UndeterminedShellArguments,
    UnsupportedShellInvocation, analyze_shell_invocation, sh_family_dialect,
    shell_interpreter_name,
};
pub use crate::shell_startup::{
    ShellOptionGroup, ShellOptionSetting, ShellOptionState, ShellStartup,
};
pub use crate::shell_variable_name::{InvalidShellVariableName, ShellVariableName};
pub use crate::template_values::template_string_alternatives;
