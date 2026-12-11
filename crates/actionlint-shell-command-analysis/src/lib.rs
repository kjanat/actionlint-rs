mod runner_file_records;
mod script_languages;
mod script_reading;
mod shell_command_options;
mod shell_dialect;
mod shell_invocation;
mod workflow_commands;

pub use crate::runner_file_records::{
    RunnerFileLineEnds, RunnerFileRecordProblem, runner_file_record_problem,
};
pub use crate::script_languages::{
    BUILTIN_SHELL_LANGUAGES, CustomShell, CustomShells, InvalidScriptLanguage,
    LANGUAGES_WITH_SHELL_COMMAND_OPTIONS, ScriptLanguage, ShellCommandOptionProblem, ShellLanguage,
    normalized_shell_command, shell_command_option, shell_language,
};
pub use crate::script_reading::{
    EnvironmentVariableAccess, EnvironmentVariableMention, RunnerFile, RunnerFileContents,
    RunnerFileWrite, RunnerFileWriteMode, ScriptReaderLanguage, ScriptReading, StandardOutputLine,
    StandardOutputWrite, UnlistedEnvironmentRead, UnlistedEnvironmentReadForm, WrittenText,
    literal_runner_file_contents, literal_standard_output_lines, read_script,
};
pub use crate::shell_command_options::{
    ShellCommandOptions, ShellOptionGroup, ShellOptionSetting, ShellOptionState,
};
pub use crate::shell_dialect::ShellDialect;
pub use crate::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInputOtherThanTheScriptFile, ShellInvocation, UndeterminedShellArguments,
    UnsupportedShellInvocation, analyze_shell_invocation, interpreter_reads_the_script_file,
    sh_family_dialect, shell_interpreter_name,
};
pub use crate::workflow_commands::{WorkflowCommandLineProblem, WorkflowCommandReader};
