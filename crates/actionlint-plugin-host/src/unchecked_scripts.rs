use std::fmt;

use actionlint_diagnostic::Location;
use actionlint_script_analysis::ScriptLanguage;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UncheckedScriptReason {
    NoPluginReadsLanguage { language: ScriptLanguage },
    UnknownShell { command: String },
    ShellSetAtRunTime { shell: String },
    RunnerPlatformUnknown,
    RunDefaultsSetAtRunTime,
    JobContainerUnknown,
}

impl UncheckedScriptReason {
    pub fn leaves_the_script_language_unknown(&self) -> bool {
        match self {
            Self::NoPluginReadsLanguage { .. } => false,
            Self::UnknownShell { .. }
            | Self::ShellSetAtRunTime { .. }
            | Self::RunnerPlatformUnknown
            | Self::RunDefaultsSetAtRunTime
            | Self::JobContainerUnknown => true,
        }
    }
}

impl fmt::Display for UncheckedScriptReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPluginReadsLanguage { language } => {
                write!(formatter, "\"{language}\": not checked (no plugin)")
            }
            Self::UnknownShell { command } => {
                write!(formatter, "\"{command}\": not checked (unknown shell)")
            }
            Self::ShellSetAtRunTime { shell } => {
                write!(
                    formatter,
                    "\"{shell}\": not checked (shell set at run time)"
                )
            }
            Self::RunnerPlatformUnknown => {
                formatter.write_str("\"run\": not checked (runner platform unknown)")
            }
            Self::RunDefaultsSetAtRunTime => {
                formatter.write_str("\"defaults.run\": not checked (set at run time)")
            }
            Self::JobContainerUnknown => {
                formatter.write_str("\"run\": not checked (job container unknown)")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UncheckedScript {
    pub reason: UncheckedScriptReason,
    pub location: Location,
    pub step_location: Location,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_reads_as_a_subject_with_its_verdict() {
        similar_asserts::assert_eq!(
            actual: [
                UncheckedScriptReason::NoPluginReadsLanguage {
                    language: ScriptLanguage::new("pwsh").unwrap(),
                },
                UncheckedScriptReason::UnknownShell {
                    command: "nix develop -c bash {0}".to_owned(),
                },
                UncheckedScriptReason::ShellSetAtRunTime {
                    shell: "${{ inputs.shell }}".to_owned(),
                },
                UncheckedScriptReason::RunnerPlatformUnknown,
                UncheckedScriptReason::RunDefaultsSetAtRunTime,
                UncheckedScriptReason::JobContainerUnknown,
            ]
            .map(|reason| reason.to_string()),
            expected: [
                r#""pwsh": not checked (no plugin)"#,
                r#""nix develop -c bash {0}": not checked (unknown shell)"#,
                r#""${{ inputs.shell }}": not checked (shell set at run time)"#,
                r#""run": not checked (runner platform unknown)"#,
                r#""defaults.run": not checked (set at run time)"#,
                r#""run": not checked (job container unknown)"#,
            ]
        );
    }
}
