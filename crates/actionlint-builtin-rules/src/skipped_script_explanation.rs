use actionlint_script_analysis::{UndeterminedShellArguments, UnsupportedShellInvocation};
use actionlint_semantic_facts::UndeterminedShell;

use crate::script_shell::UncheckedScriptShell;

pub(crate) const UNPARSED_SCRIPT_EXPLANATION: &str =
    "cannot check a run script that fails to parse";

pub(crate) fn skipped_script_explanation(unchecked: &UncheckedScriptShell) -> String {
    match unchecked {
        UncheckedScriptShell::UnsupportedInvocation { command, reason } => match reason {
            UnsupportedShellInvocation::UnrecognizedInterpreter => format!(
                "cannot check the run scripts under shell \"{command}\", a shell other than bash and sh"
            ),
            UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile => format!(
                "cannot check the run scripts under shell \"{command}\", where the shell reads no script file from {{0}}"
            ),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::TemplateExpression,
            ) => format!(
                "cannot check the run scripts under shell \"{command}\", whose arguments hold an expression"
            ),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules,
            ) => format!(
                "cannot check the run scripts under shell \"{command}\" outside Linux and macOS runners, where the program decides the meaning of single quotes"
            ),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::OptionOutsideTheInterpreterTable,
            ) => format!(
                "cannot check the run scripts under shell \"{command}\", whose options lie outside the known options of that shell"
            ),
        },
        UncheckedScriptShell::SelectedByExpression => {
            "cannot check the run scripts whose shell holds an expression".to_owned()
        }
        UncheckedScriptShell::RunnerDefaultOnWindows => {
            "cannot check the run scripts without a shell on Windows runners, which run them in PowerShell"
                .to_owned()
        }
        UncheckedScriptShell::RunnerDefaultOnUndeterminedPlatform => {
            "cannot check the run scripts without a shell on runners of unknown platform".to_owned()
        }
        UncheckedScriptShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression) => {
            "cannot check the run scripts under run defaults written as an expression".to_owned()
        }
        UncheckedScriptShell::Undetermined(UndeterminedShell::JobContainerUndetermined) => {
            "cannot check the run scripts without a shell in a job whose container image is an expression or missing"
                .to_owned()
        }
        UncheckedScriptShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell) => {
            "cannot check the run scripts without a shell in a composite action".to_owned()
        }
    }
}
