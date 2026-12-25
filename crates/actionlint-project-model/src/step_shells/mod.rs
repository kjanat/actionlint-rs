mod script_languages;
mod script_shell;
mod shell_command_options;
mod shell_dialect;
mod shell_invocation;

pub use crate::step_shells::script_languages::{
    BUILTIN_SHELL_LANGUAGES, CustomShell, CustomShells, InvalidScriptLanguage,
    LANGUAGES_WITH_SHELL_COMMAND_OPTIONS, ScriptLanguage, ShellCommandOptionProblem, ShellLanguage,
    normalized_shell_command, shell_command_option, shell_language,
};
pub use crate::step_shells::script_shell::{
    DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER, DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS,
    DEFAULT_SHELL_COMMAND_ON_WINDOWS, ScriptShell, UncheckedScriptShell, posix_shell_invocation,
    shell_argument_platform,
};
pub use crate::step_shells::shell_command_options::{
    ShellCommandOptions, ShellOptionGroup, ShellOptionSetting, ShellOptionState,
};
pub use crate::step_shells::shell_dialect::ShellDialect;
pub use crate::step_shells::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInputOtherThanTheScriptFile, ShellInvocation, UndeterminedShellArguments,
    UnsupportedShellInvocation, analyze_shell_invocation, interpreter_reads_the_script_file,
    sh_family_dialect, shell_interpreter_name,
};
