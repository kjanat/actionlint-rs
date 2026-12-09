mod script_diagnostics;
mod script_facts;
#[cfg(feature = "shellcheck")]
mod shell_argument_proofs;
mod shell_invocation;
mod shell_startup;
#[cfg(feature = "shellcheck")]
mod shell_variable_uses;
#[cfg(feature = "shellcheck")]
mod shellcheck;
#[cfg(feature = "shellcheck")]
mod template_values;
#[cfg(feature = "shellcheck")]
mod templated_script;

pub use crate::script_diagnostics::{
    ScriptDiagnosis, ScriptDiagnosisCompleteness, ScriptDiagnostics, ScriptFinding,
    ScriptFindingCode, ScriptFindingSeverity, ShellDialect, ShellScript,
};
pub use crate::script_facts::{
    ScriptComment, ScriptFactSet, ScriptFacts, ScriptWrite, ScriptWriteTarget,
};
#[cfg(feature = "shellcheck")]
pub use crate::shell_argument_proofs::{ShellArgumentProofs, prove_shell_arguments};
pub use crate::shell_invocation::{
    InvalidShellArgument, InvalidShellArguments, ShellArgumentPlatform, ShellCommandOrigin,
    ShellInvocation, UndeterminedShellArguments, UnsupportedShellInvocation,
    analyze_shell_invocation,
};
pub use crate::shell_startup::{
    ShellOptionGroup, ShellOptionSetting, ShellOptionState, ShellStartup, is_shell_variable_name,
};
#[cfg(feature = "shellcheck")]
pub use crate::shell_variable_uses::{
    ShellParseFailure, ShellReadByComputedName, ShellVariableOccurrence, ShellVariableUses,
    UnplacedShellUse, shell_variable_uses,
};
#[cfg(feature = "shellcheck")]
pub use crate::shellcheck::ShellCheck;
#[cfg(feature = "shellcheck")]
pub use crate::template_values::template_string_alternatives;
#[cfg(feature = "shellcheck")]
pub use crate::templated_script::{
    ReportedWhen, TemplateAssignment, TemplatedDiagnosis, TemplatedFinding,
};
