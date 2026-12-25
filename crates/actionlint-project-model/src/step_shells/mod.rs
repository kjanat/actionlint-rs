mod possible_step_shells;
mod run_script_environment_names;
mod script_languages;
mod script_shell;
mod shell_command_options;
mod shell_dialect;
mod shell_invocation;
mod shell_outcomes;

pub use crate::step_shells::possible_step_shells::{
    DefaultShellFromTheMatrix, PossibleStepShell, ShellProgramLookup, StepShellCommandLine,
    StepShellOrigin, StepShellPlace, UnknownStepShell, default_shell_from_the_matrix_of_the_job,
    default_shell_that_the_matrix_of_the_job_leaves_empty, possible_step_shells,
    shell_argument_platform,
};
pub use crate::step_shells::run_script_environment_names::{
    RUNTIME_ENVIRONMENT_NAMES, RunScriptEnvironmentNames, run_script_environment_names,
};
pub use crate::step_shells::script_languages::{
    BUILTIN_SHELL_LANGUAGES, CustomShell, CustomShells, InvalidScriptLanguage,
    LANGUAGES_WITH_SHELL_COMMAND_OPTIONS, ScriptLanguage, ShellCommandOptionProblem, ShellLanguage,
    normalized_shell_command, shell_command_option, shell_language,
};
pub use crate::step_shells::script_shell::{
    ScriptShell, UncheckedScriptShell, posix_shell_invocation,
};
pub use crate::step_shells::shell_command_options::{
    ShellCommandOptions, ShellOptionGroup, ShellOptionSetting, ShellOptionState,
};
pub use crate::step_shells::shell_dialect::ShellDialect;
pub use crate::step_shells::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInputOtherThanTheScriptFile, ShellInvocation, UndeterminedShellArguments,
    UnsupportedShellInvocation, analyze_shell_invocation, interpreter_reads_the_script_file,
};
pub use crate::step_shells::shell_outcomes::{
    ShFamilyShell, ShFamilyShellInput, ShellOutcome, StepShellCommand, UnknownScriptLanguageReason,
    shell_outcomes,
};
