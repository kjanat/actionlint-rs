mod runner_file_records;
mod script_languages;
mod script_reading;
mod shell_dialect;
mod shell_invocation;
mod shell_startup;
mod template_values;
mod workflow_commands;

pub use crate::runner_file_records::{RunnerFileRecordProblem, runner_file_record_problem};
pub use crate::script_languages::{
    BUILTIN_SHELL_LANGUAGES, CustomShell, CustomShells, InvalidScriptLanguage,
    LANGUAGES_WITH_STARTUP_OPTIONS, ScriptLanguage, ShellLanguage, StartupOptionProblem,
    normalized_shell_command, shell_language, startup_option,
};
pub use crate::script_reading::{
    EnvironmentVariableAccess, EnvironmentVariableMention, RunnerFile, RunnerFileContents,
    RunnerFileWrite, RunnerFileWriteMode, ScriptReaderLanguage, ScriptReading, StandardOutputLine,
    StandardOutputWrite, UnlistedEnvironmentRead, UnlistedEnvironmentReadForm, WrittenText,
    literal_runner_file_contents, literal_standard_output_lines, read_script,
};
pub use crate::shell_dialect::ShellDialect;
pub use crate::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInvocation, UndeterminedShellArguments, UnsupportedShellInvocation,
    analyze_shell_invocation, sh_family_dialect, shell_interpreter_name,
};
pub use crate::shell_startup::{
    ShellOptionGroup, ShellOptionSetting, ShellOptionState, ShellStartup, is_shell_variable_name,
};
pub use crate::template_values::template_string_alternatives;
pub use crate::workflow_commands::{WorkflowCommandLineProblem, WorkflowCommandReader};
