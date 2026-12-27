use std::fmt;

use actionlint_diagnostics::Location;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_project_model::step_shells::UnknownScriptLanguageReason;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UncheckedScriptReason {
    NoProviderReadsLanguage { language: ScriptLanguage },
    ScriptLanguageUnknown(UnknownScriptLanguageReason),
}

impl UncheckedScriptReason {
    pub fn leaves_the_script_language_unknown(&self) -> bool {
        match self {
            Self::NoProviderReadsLanguage { .. } => false,
            Self::ScriptLanguageUnknown(_) => true,
        }
    }
}

impl fmt::Display for UncheckedScriptReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoProviderReadsLanguage { language } => {
                write!(formatter, "\"{language}\": not checked (no plugin)")
            }
            Self::ScriptLanguageUnknown(reason) => {
                write_unknown_script_language_reason(reason, formatter)
            }
        }
    }
}

fn write_unknown_script_language_reason(
    reason: &UnknownScriptLanguageReason,
    formatter: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    match reason {
        UnknownScriptLanguageReason::UnknownShell { command } => {
            let command = with_unusual_characters_by_code_point(command);
            write!(formatter, "\"{command}\": not checked (unknown shell)")
        }
        UnknownScriptLanguageReason::ShellSetAtRunTime { shell } => {
            let shell = with_unusual_characters_by_code_point(shell);
            write!(
                formatter,
                "\"{shell}\": not checked (shell set at run time)"
            )
        }
        UnknownScriptLanguageReason::RunnerPlatformUnknown { reason } => write!(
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
        UnknownScriptLanguageReason::RunDefaultsSetAtRunTime => {
            formatter.write_str("\"defaults.run\": not checked (set at run time)")
        }
        UnknownScriptLanguageReason::JobContainerUnknown => {
            formatter.write_str("\"run\": not checked (job container unknown)")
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UncheckedScript {
    pub reason: UncheckedScriptReason,
    /// The written shell of the script, or the step when no shell is written.
    pub location: Location,
    pub step_location: Location,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_reads_as_a_subject_with_its_verdict() {
        let no_plugin = UncheckedScriptReason::NoProviderReadsLanguage {
            language: ScriptLanguage::new("pwsh").unwrap(),
        };
        let script_language_unknown = [
            UnknownScriptLanguageReason::UnknownShell {
                command: "nix develop -c bash {0}".to_owned(),
            },
            UnknownScriptLanguageReason::ShellSetAtRunTime {
                shell: "${{ inputs.shell }}".to_owned(),
            },
            UnknownScriptLanguageReason::RunnerPlatformUnknown {
                reason: UndeterminedRunnerPlatform::JobCallsAReusableWorkflow,
            },
            UnknownScriptLanguageReason::RunnerPlatformUnknown {
                reason: UndeterminedRunnerPlatform::JobWithoutRunsOn,
            },
            UnknownScriptLanguageReason::RunnerPlatformUnknown {
                reason: UndeterminedRunnerPlatform::RunsOnFromAnExpression,
            },
            UnknownScriptLanguageReason::RunnerPlatformUnknown {
                reason: UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform,
            },
            UnknownScriptLanguageReason::RunnerPlatformUnknown {
                reason: UndeterminedRunnerPlatform::RunsOnLabelsOfDifferentPlatforms,
            },
            UnknownScriptLanguageReason::RunnerPlatformUnknown {
                reason: UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller,
            },
            UnknownScriptLanguageReason::RunnerPlatformUnknown {
                reason: UndeterminedRunnerPlatform::WorkflowDefaultsForEveryJob,
            },
            UnknownScriptLanguageReason::RunDefaultsSetAtRunTime,
            UnknownScriptLanguageReason::JobContainerUnknown,
        ]
        .map(UncheckedScriptReason::ScriptLanguageUnknown);
        similar_asserts::assert_eq!(
            actual: std::iter::once(no_plugin)
                .chain(script_language_unknown)
                .map(|reason| reason.to_string())
                .collect::<Vec<_>>(),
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
                UnknownScriptLanguageReason::UnknownShell {
                    command: "ba\u{200B}sh".to_owned(),
                },
                UnknownScriptLanguageReason::ShellSetAtRunTime {
                    shell: "${{ inputs.shell }}\t".to_owned(),
                },
            ]
            .map(|reason| UncheckedScriptReason::ScriptLanguageUnknown(reason).to_string()),
            expected: [
                r#""baU+200Bsh": not checked (unknown shell)"#,
                r#""${{ inputs.shell }}U+0009": not checked (shell set at run time)"#,
            ]
        );
    }
}
