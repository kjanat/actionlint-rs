mod run_script_variables;
mod script_reader_choice;
mod script_reading;
mod shell_commands;
mod shell_variable_name;
mod template_places;

pub use crate::run_script_variables::{
    ComputedNameUse, ComputedNameUseInScript, RunScriptReadingFailure, RunScriptVariables,
    ShellVariablePlace, ShellVariablePlaceKind, UNCLOSED_OPENING_BRACE_LIMIT,
    read_run_script_variables,
};
pub use crate::script_reader_choice::{
    ScriptReaderChoice, distinct_script_reader_choices, script_reader_choice,
};
pub use crate::script_reading::{
    EnvironmentVariableAccess, EnvironmentVariableMention, RunnerFile, RunnerFileContents,
    RunnerFileWrite, RunnerFileWriteMode, ScriptReaderLanguage, ScriptReading, StandardOutputLine,
    StandardOutputWrite, UnlistedEnvironmentRead, UnlistedEnvironmentReadForm, WrittenText,
    literal_runner_file_contents, literal_standard_output_lines, read_script,
};
pub use crate::shell_commands::{
    ShellCommand, ShellCommandAssignment, ShellCommandInput, ShellCommandWord, read_shell_commands,
};
pub use crate::shell_variable_name::{InvalidShellVariableName, ShellVariableName};
pub use crate::template_places::{
    CommandPrintingItsArguments, QuotingAroundTemplate, TemplateInShellScript,
    TemplatePlaceInShellScript, read_template_places_in_shell_script,
};
