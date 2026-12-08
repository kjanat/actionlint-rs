mod script_diagnostics;
mod script_facts;
mod shell_invocation;
mod shell_startup;
mod shellcheck;
mod template_values;
mod templated_script;

pub use crate::script_diagnostics::{
    ScriptDiagnostics, ScriptFinding, ScriptFindingCode, ScriptFindingSeverity, ShellDialect,
    ShellScript,
};
pub use crate::script_facts::{
    ScriptComment, ScriptFactSet, ScriptFacts, ScriptWrite, ScriptWriteTarget,
};
pub use crate::shell_invocation::{
    ShellArgumentPlatform, ShellCommandOrigin, ShellInvocation, UnsupportedShellInvocation,
    analyze_shell_invocation,
};
pub use crate::shell_startup::{
    ShellOptionGroup, ShellOptionSetting, ShellOptionState, ShellStartup,
};
pub use crate::shellcheck::ShellCheck;
pub use crate::templated_script::{ReportedWhen, TemplateAssignment, TemplatedFinding};
