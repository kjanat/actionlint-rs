#[cfg(feature = "shellcheck")]
mod errexit_status_reads;
#[cfg(feature = "shellcheck")]
mod literal_script_output;
#[cfg(feature = "shellcheck")]
mod runner_file_writes;
mod script_comments_and_writes;
mod script_languages;
#[cfg(feature = "shellcheck")]
mod shell_argument_proofs;
mod shell_dialect;
mod shell_invocation;
mod shell_startup;
#[cfg(feature = "shellcheck")]
mod shell_variable_uses;
#[cfg(feature = "shellcheck")]
mod shellcheck_positions;
mod template_values;
mod workflow_commands;

#[cfg(feature = "shellcheck")]
pub use crate::errexit_status_reads::{
    StatusReadsAfterErrexitCommands, status_reads_after_errexit_commands,
};
#[cfg(feature = "shellcheck")]
pub use crate::literal_script_output::{
    LiteralStandardOutput, StandardOutputLine, StandardOutputRest, literal_standard_output,
};
#[cfg(feature = "shellcheck")]
pub use crate::runner_file_writes::{
    RunnerFile, RunnerFileContents, RunnerFileRecordProblem, RunnerFileWrites,
    literal_runner_file_writes, runner_file_record_problem,
};
pub use crate::script_comments_and_writes::{
    ScriptComment, ScriptCommentAndWriteReader, ScriptCommentsAndWrites, ScriptWrite,
    ScriptWriteTarget,
};
pub use crate::script_languages::{
    BUILTIN_SHELL_LANGUAGES, CustomShell, CustomShells, InvalidScriptLanguage,
    LANGUAGES_WITH_STARTUP_OPTIONS, ScriptLanguage, ShellLanguage, StartupOptionProblem,
    normalized_shell_command, shell_language, startup_option,
};
#[cfg(feature = "shellcheck")]
pub use crate::shell_argument_proofs::{ShellArgumentProofs, prove_shell_arguments};
pub use crate::shell_dialect::ShellDialect;
pub use crate::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInvocation, UndeterminedShellArguments, UnsupportedShellInvocation,
    analyze_shell_invocation, sh_family_dialect, shell_interpreter_name,
};
pub use crate::shell_startup::{
    ShellOptionGroup, ShellOptionSetting, ShellOptionState, ShellStartup, is_shell_variable_name,
};
#[cfg(feature = "shellcheck")]
pub use crate::shell_variable_uses::{
    ShellParseFailure, ShellReadByComputedName, ShellVariableOccurrence, ShellVariableUses,
    UnplacedShellUse, shell_variable_uses,
};
pub use crate::template_values::template_string_alternatives;
pub use crate::workflow_commands::{WorkflowCommandLineProblem, WorkflowCommandReader};
