use std::fmt;

use actionlint_diagnostic::Location;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UncheckedScriptReason {
    NoPluginReadsLanguage { language: ScriptLanguage },
    UnknownShell { command: String },
    ShellSetAtRunTime { shell: String },
    RunnerPlatformUnknown { reason: UndeterminedRunnerPlatform },
    RunDefaultsSetAtRunTime,
    JobContainerUnknown,
}

impl UncheckedScriptReason {
    pub fn leaves_the_script_language_unknown(&self) -> bool {
        match self {
            Self::NoPluginReadsLanguage { .. } => false,
            Self::UnknownShell { .. }
            | Self::ShellSetAtRunTime { .. }
            | Self::RunnerPlatformUnknown { .. }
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
                let command = with_unusual_characters_by_code_point(command);
                write!(formatter, "\"{command}\": not checked (unknown shell)")
            }
            Self::ShellSetAtRunTime { shell } => {
                let shell = with_unusual_characters_by_code_point(shell);
                write!(
                    formatter,
                    "\"{shell}\": not checked (shell set at run time)"
                )
            }
            Self::RunnerPlatformUnknown { reason } => write!(
                formatter,
                "\"run\": not checked ({})",
                match reason {
                    UndeterminedRunnerPlatform::JobCallsAReusableWorkflow => "job calls a workflow",
                    UndeterminedRunnerPlatform::JobWithoutRunsOn => "job without runs-on",
                    UndeterminedRunnerPlatform::RunsOnFromAnExpression => "runs-on set at run time",
                    UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform => {
                        "runs-on names no platform"
                    }
                    UndeterminedRunnerPlatform::RunsOnLabelsOfDifferentPlatforms => {
                        "runs-on names two platforms"
                    }
                    UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller => {
                        "caller unknown"
                    }
                    UndeterminedRunnerPlatform::WorkflowDefaultsForEveryJob => {
                        "workflow defaults"
                    }
                }
            ),
            Self::RunDefaultsSetAtRunTime => {
                formatter.write_str("\"defaults.run\": not checked (set at run time)")
            }
            Self::JobContainerUnknown => {
                formatter.write_str("\"run\": not checked (job container unknown)")
            }
        }
    }
}

fn with_unusual_characters_by_code_point(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_ascii_graphic() || character == ' ' || character.is_alphanumeric() {
                character.to_string()
            } else {
                format!("U+{:04X}", u32::from(character))
            }
        })
        .collect()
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
                UncheckedScriptReason::RunnerPlatformUnknown {
                    reason: UndeterminedRunnerPlatform::JobCallsAReusableWorkflow,
                },
                UncheckedScriptReason::RunnerPlatformUnknown {
                    reason: UndeterminedRunnerPlatform::JobWithoutRunsOn,
                },
                UncheckedScriptReason::RunnerPlatformUnknown {
                    reason: UndeterminedRunnerPlatform::RunsOnFromAnExpression,
                },
                UncheckedScriptReason::RunnerPlatformUnknown {
                    reason: UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform,
                },
                UncheckedScriptReason::RunnerPlatformUnknown {
                    reason: UndeterminedRunnerPlatform::RunsOnLabelsOfDifferentPlatforms,
                },
                UncheckedScriptReason::RunnerPlatformUnknown {
                    reason: UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller,
                },
                UncheckedScriptReason::RunnerPlatformUnknown {
                    reason: UndeterminedRunnerPlatform::WorkflowDefaultsForEveryJob,
                },
                UncheckedScriptReason::RunDefaultsSetAtRunTime,
                UncheckedScriptReason::JobContainerUnknown,
            ]
            .map(|reason| reason.to_string()),
            expected: [
                r#""pwsh": not checked (no plugin)"#,
                r#""nix develop -c bash {0}": not checked (unknown shell)"#,
                r#""${{ inputs.shell }}": not checked (shell set at run time)"#,
                r#""run": not checked (job calls a workflow)"#,
                r#""run": not checked (job without runs-on)"#,
                r#""run": not checked (runs-on set at run time)"#,
                r#""run": not checked (runs-on names no platform)"#,
                r#""run": not checked (runs-on names two platforms)"#,
                r#""run": not checked (caller unknown)"#,
                r#""run": not checked (workflow defaults)"#,
                r#""defaults.run": not checked (set at run time)"#,
                r#""run": not checked (job container unknown)"#,
            ]
        );
    }

    #[test]
    fn a_shell_with_an_invisible_character_names_it_by_code_point() {
        similar_asserts::assert_eq!(
            actual: [
                UncheckedScriptReason::UnknownShell {
                    command: "ba\u{200B}sh".to_owned(),
                },
                UncheckedScriptReason::ShellSetAtRunTime {
                    shell: "${{ inputs.shell }}\t".to_owned(),
                },
            ]
            .map(|reason| reason.to_string()),
            expected: [
                r#""baU+200Bsh": not checked (unknown shell)"#,
                r#""${{ inputs.shell }}U+0009": not checked (shell set at run time)"#,
            ]
        );
    }
}
