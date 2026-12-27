use actionlint_diagnostics::source_text::SourceText;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;

use crate::step_shells::possible_step_shells::PossibleStepShell;
use crate::step_shells::possible_step_shells::StepShellCommandLine;
use crate::step_shells::possible_step_shells::StepShellOrigin;
use crate::step_shells::possible_step_shells::UnknownStepShell;
use crate::step_shells::script_languages::CustomShells;
use crate::step_shells::script_languages::ScriptLanguage;
use crate::step_shells::script_languages::ShellLanguage;
use crate::step_shells::shell_command_options::ShellOptionSetting;
use crate::step_shells::shell_dialect::ShellDialect;
use crate::step_shells::shell_invocation::ShellInvocation;
use crate::step_shells::shell_invocation::UnsupportedShellInvocation;
use crate::step_shells::shell_invocation::sh_family_dialect;
use crate::step_shells::shell_invocation::shell_interpreter_name;
use crate::step_site_settings::EffectiveShell;
use crate::step_site_settings::UndeterminedShell;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellOutcome {
    Command {
        language: ScriptLanguage,
        shell: StepShellCommand,
    },
    ScriptLanguageUnknown(UnknownScriptLanguageReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepShellCommand {
    pub command_line: String,
    pub origin: StepShellOrigin,
    pub interpreter: String,
    pub sh_family: Option<ShFamilyShell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShFamilyShell {
    pub dialect: ShellDialect,
    pub input: ShFamilyShellInput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShFamilyShellInput {
    ScriptFile(Vec<ShellOptionSetting>),
    InvalidArguments,
    Unsupported(UnsupportedShellInvocation),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UnknownScriptLanguageReason {
    UnknownShell { command: String },
    ShellSetAtRunTime { shell: String },
    RunnerPlatformUnknown { reason: UndeterminedRunnerPlatform },
    RunDefaultsSetAtRunTime,
    JobContainerUnknown,
}

pub fn shell_outcomes(
    shell: EffectiveShell<'_>,
    possible_shells: &[PossibleStepShell],
    source: &SourceText,
    custom_shells: &CustomShells,
) -> Vec<ShellOutcome> {
    possible_shells
        .iter()
        .filter_map(|possible_shell| {
            let reason = match possible_shell {
                PossibleStepShell::Command(command) => {
                    return Some(command_outcome(command, custom_shells));
                }
                PossibleStepShell::Unknown(UnknownStepShell::SelectedByExpression) => {
                    UnknownScriptLanguageReason::ShellSetAtRunTime {
                        shell: written_shell(shell, source).unwrap_or_default().to_owned(),
                    }
                }
                PossibleStepShell::Unknown(
                    UnknownStepShell::RunnerDefaultOnUndeterminedPlatform(reason),
                ) => UnknownScriptLanguageReason::RunnerPlatformUnknown { reason: *reason },
                PossibleStepShell::Unknown(
                    UnknownStepShell::DefaultInAnUndeterminedJobContainer,
                ) => UnknownScriptLanguageReason::JobContainerUnknown,
                PossibleStepShell::Unknown(UnknownStepShell::Undetermined(reason)) => {
                    match reason {
                        UndeterminedShell::CompositeStepWithoutShell => return None,
                        UndeterminedShell::RunDefaultsWrittenAsExpression => {
                            UnknownScriptLanguageReason::RunDefaultsSetAtRunTime
                        }
                    }
                }
            };
            Some(ShellOutcome::ScriptLanguageUnknown(reason))
        })
        .collect()
}

fn written_shell<'source>(
    shell: EffectiveShell<'_>,
    source: &'source SourceText,
) -> Option<&'source str> {
    match shell {
        EffectiveShell::Selected { selection, .. } => source.slice(selection.span()),
        EffectiveShell::Default(_) | EffectiveShell::Undetermined(_) => None,
    }
}

fn command_outcome(command: &StepShellCommandLine, custom_shells: &CustomShells) -> ShellOutcome {
    let command_line = command.text.as_str();
    let interpreter = shell_interpreter_name(command_line);
    let (language, sh_family) = match command.language(custom_shells) {
        ShellLanguage::BuiltinShell(language) => (
            language,
            sh_family_dialect(interpreter).map(|dialect| ShFamilyShell {
                dialect,
                input: sh_family_shell_input(command.invocation()),
            }),
        ),
        ShellLanguage::CustomShell(custom) => (
            custom.language().clone(),
            custom
                .language()
                .sh_family_dialect()
                .map(|dialect| ShFamilyShell {
                    dialect,
                    input: ShFamilyShellInput::ScriptFile(custom.shell_command_options().to_vec()),
                }),
        ),
        ShellLanguage::UnknownCustomShell => {
            return ShellOutcome::ScriptLanguageUnknown(
                UnknownScriptLanguageReason::UnknownShell {
                    command: command_line.to_owned(),
                },
            );
        }
    };
    ShellOutcome::Command {
        language,
        shell: StepShellCommand {
            command_line: command_line.to_owned(),
            origin: command.origin,
            interpreter: interpreter.to_owned(),
            sh_family,
        },
    }
}

fn sh_family_shell_input(invocation: ShellInvocation) -> ShFamilyShellInput {
    match invocation {
        ShellInvocation::ReadsRunBlockAsScriptFile {
            shell_command_options,
            ..
        } => ShFamilyShellInput::ScriptFile(shell_command_options.settings().to_vec()),
        ShellInvocation::StopsBeforeTheScript(_) => ShFamilyShellInput::InvalidArguments,
        ShellInvocation::Unsupported(reason) => ShFamilyShellInput::Unsupported(reason),
    }
}
