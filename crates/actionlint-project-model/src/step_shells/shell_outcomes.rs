use actionlint_github_actions_expressions::string_alternatives::template_string_alternatives;
use actionlint_github_actions_expressions::syntax::{Expression, ExpressionKind};
use actionlint_source_text::SourceText;
use actionlint_workflow_documents::model::{
    EmbeddedExpression, InterpolatedSegment, Job, RawValue, RawValueKind, ScalarValue, Templated,
};
use actionlint_workflow_documents::model_queries::{
    MatrixDomains, MatrixKeyDomain, MatrixKeyPresence, MatrixKeyValues, RunnerPlatform,
    UndeterminedRunnerPlatform, matrix_combinations_of, matrix_domains_of,
};

use crate::step_shells::script_languages::{
    CustomShells, ScriptLanguage, ShellLanguage, shell_language,
};
use crate::step_shells::script_shell::{
    DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER, DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS,
    DEFAULT_SHELL_COMMAND_ON_WINDOWS, shell_argument_platform,
};
use crate::step_shells::shell_command_options::ShellOptionSetting;
use crate::step_shells::shell_dialect::ShellDialect;
use crate::step_shells::shell_invocation::{
    ShellArgumentPlatform, ShellCommandOrigin, ShellInvocation, UnsupportedShellInvocation,
    analyze_shell_invocation, sh_family_dialect, shell_interpreter_name,
};
use crate::step_site_settings::{EffectiveShell, SettingOrigin, UndeterminedShell};

const MAXIMUM_SHELL_OUTCOMES: usize = 32;

const MATRIX_CONTEXT: &str = "matrix";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepShellOrigin {
    Selected(SettingOrigin),
    RunnerDefault,
    JobContainerDefault,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnknownScriptLanguageReason {
    UnknownShell { command: String },
    ShellSetAtRunTime { shell: String },
    RunnerPlatformUnknown { reason: UndeterminedRunnerPlatform },
    RunDefaultsSetAtRunTime,
    JobContainerUnknown,
}

pub fn shell_outcomes(
    shell: EffectiveShell<'_>,
    runner_platform: RunnerPlatform,
    job: Option<&Job>,
    source: &SourceText,
    custom_shells: &CustomShells,
) -> Vec<ShellOutcome> {
    let argument_platform = shell_argument_platform(runner_platform);
    let selected = |command_line: &str, origin| {
        command_outcome(
            command_line,
            StepShellOrigin::Selected(origin),
            ShellCommandOrigin::Selected,
            argument_platform,
            custom_shells,
        )
    };
    match shell {
        EffectiveShell::Selected { selection, origin } => {
            match literal_command_lines(selection, job) {
                Some(command_lines) => command_lines
                    .iter()
                    .map(|command_line| selected(command_line, origin))
                    .collect(),
                None => vec![ShellOutcome::ScriptLanguageUnknown(
                    UnknownScriptLanguageReason::ShellSetAtRunTime {
                        shell: source
                            .slice(selection.span())
                            .unwrap_or_default()
                            .to_owned(),
                    },
                )],
            }
        }
        // The runner runs a script without a shell through bash on Linux and macOS.
        //
        // - [`ScriptHandler.cs`, line 201][default-shell]
        //
        // [default-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L201
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        } => vec![command_outcome(
            DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS,
            StepShellOrigin::RunnerDefault,
            ShellCommandOrigin::RunnerDefault,
            argument_platform,
            custom_shells,
        )],
        // The runner runs a script without a shell through pwsh on Windows.
        //
        // - [`ScriptHandler.cs`, line 190][windows-default-shell]
        //
        // [windows-default-shell]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/ScriptHandler.cs#L190
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows,
        } => vec![command_outcome(
            DEFAULT_SHELL_COMMAND_ON_WINDOWS,
            StepShellOrigin::RunnerDefault,
            ShellCommandOrigin::RunnerDefault,
            argument_platform,
            custom_shells,
        )],
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Undetermined(reason),
        } => vec![ShellOutcome::ScriptLanguageUnknown(
            UnknownScriptLanguageReason::RunnerPlatformUnknown { reason },
        )],
        EffectiveShell::JobContainerDefault => vec![command_outcome(
            DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER,
            StepShellOrigin::JobContainerDefault,
            ShellCommandOrigin::RunnerDefault,
            ShellArgumentPlatform::Unix,
            custom_shells,
        )],
        EffectiveShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell) => Vec::new(),
        EffectiveShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression) => {
            vec![ShellOutcome::ScriptLanguageUnknown(
                UnknownScriptLanguageReason::RunDefaultsSetAtRunTime,
            )]
        }
        EffectiveShell::Undetermined(UndeterminedShell::JobContainerUndetermined) => {
            vec![ShellOutcome::ScriptLanguageUnknown(
                UnknownScriptLanguageReason::JobContainerUnknown,
            )]
        }
    }
}

fn literal_command_lines(selection: &Templated<String>, job: Option<&Job>) -> Option<Vec<String>> {
    let Some(combinations) = job
        .and_then(matrix_combinations_of)
        .filter(|combinations| !combinations.is_empty())
    else {
        let keys_with_several_values: Vec<String> = matrix_keys_in(selection)
            .into_iter()
            .filter(|key| {
                job.and_then(|job| matrix_key_outcomes(key, job))
                    .is_none_or(|values| values.len() > 1)
            })
            .collect();
        let varying_key = match keys_with_several_values.as_slice() {
            [] => None,
            [key] => Some(key),
            [_, _, ..] => return None,
        };
        let Some(varying_key) = varying_key else {
            return command_lines_with(selection, |expression| {
                template_string_alternatives(&expression.text)
                    .or_else(|| matrix_key_outcomes(&matrix_key(&expression.expression)?, job?))
            });
        };
        let mut command_lines: Vec<String> = Vec::new();
        for value in matrix_key_outcomes(varying_key, job?)? {
            let with_this_value = command_lines_with(selection, |expression| {
                template_string_alternatives(&expression.text).or_else(|| {
                    let key = matrix_key(&expression.expression)?;
                    if key == *varying_key {
                        Some(vec![value.clone()])
                    } else {
                        matrix_key_outcomes(&key, job?)
                    }
                })
            })?;
            for command_line in with_this_value {
                if command_lines.contains(&command_line) {
                    continue;
                }
                if command_lines.len() == MAXIMUM_SHELL_OUTCOMES {
                    return None;
                }
                command_lines.push(command_line);
            }
        }
        return Some(command_lines);
    };
    let mut command_lines: Vec<String> = Vec::new();
    for combination in &combinations {
        let in_combination = command_lines_with(selection, |expression| {
            template_string_alternatives(&expression.text).or_else(|| {
                let key = matrix_key(&expression.expression)?;
                let (_, value) = combination.iter().find(|(name, _)| *name == key)?;
                Some(vec![string_value(value)?])
            })
        })?;
        for command_line in in_combination {
            if command_lines.contains(&command_line) {
                continue;
            }
            if command_lines.len() == MAXIMUM_SHELL_OUTCOMES {
                return None;
            }
            command_lines.push(command_line);
        }
    }
    Some(command_lines)
}

fn command_lines_with(
    selection: &Templated<String>,
    expression_outcomes: impl Fn(&EmbeddedExpression) -> Option<Vec<String>>,
) -> Option<Vec<String>> {
    let parts: Vec<Vec<String>> = match selection {
        Templated::Literal(literal) => vec![vec![literal.value.clone()]],
        Templated::SingleExpression(expression) => vec![expression_outcomes(expression)?],
        Templated::Interpolated(interpolated) => interpolated
            .segments
            .iter()
            .map(|segment| match segment {
                InterpolatedSegment::Text(text) => Some(vec![text.value.clone()]),
                InterpolatedSegment::Expression(expression) => expression_outcomes(expression),
            })
            .collect::<Option<_>>()?,
    };
    let mut command_lines = vec![String::new()];
    for alternatives in parts {
        let mut extended: Vec<String> = Vec::new();
        for command_line in &command_lines {
            for alternative in &alternatives {
                let joined = format!("{command_line}{alternative}");
                if extended.contains(&joined) {
                    continue;
                }
                if extended.len() == MAXIMUM_SHELL_OUTCOMES {
                    return None;
                }
                extended.push(joined);
            }
        }
        command_lines = extended;
    }
    Some(command_lines)
}

fn matrix_keys_in(selection: &Templated<String>) -> Vec<String> {
    let expressions: Vec<&EmbeddedExpression> = match selection {
        Templated::Literal(_) => Vec::new(),
        Templated::SingleExpression(expression) => vec![expression],
        Templated::Interpolated(interpolated) => interpolated
            .segments
            .iter()
            .filter_map(|segment| match segment {
                InterpolatedSegment::Text(_) => None,
                InterpolatedSegment::Expression(expression) => Some(expression),
            })
            .collect(),
    };
    let mut keys: Vec<String> = Vec::new();
    for key in expressions
        .into_iter()
        .filter_map(|expression| matrix_key(&expression.expression))
    {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

fn matrix_key(expression: &Expression) -> Option<String> {
    let ExpressionKind::PropertyDereference { receiver, property } = &expression.kind else {
        return None;
    };
    let ExpressionKind::ContextAccess(context) = &receiver.kind else {
        return None;
    };
    if context.case_insensitive_name() != MATRIX_CONTEXT {
        return None;
    }
    Some(property.case_insensitive_name().to_owned())
}

fn string_value(value: &RawValue) -> Option<String> {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::String(text)) => Some(text.clone()),
        RawValueKind::Scalar(_)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Sequence(_)
        | RawValueKind::Mapping(_)
        | RawValueKind::Unavailable => None,
    }
}

fn matrix_key_outcomes(key: &str, job: &Job) -> Option<Vec<String>> {
    let MatrixDomains::Keys(keys) = matrix_domains_of(job) else {
        return None;
    };
    let Some(MatrixKeyDomain {
        values: MatrixKeyValues::Enumerated(values),
        presence: MatrixKeyPresence::InEveryCombination,
        ..
    }) = keys.iter().find(|domain| domain.name == key)
    else {
        return None;
    };
    values.iter().map(|value| string_value(value)).collect()
}

fn command_outcome(
    command_line: &str,
    origin: StepShellOrigin,
    command_origin: ShellCommandOrigin,
    argument_platform: ShellArgumentPlatform,
    custom_shells: &CustomShells,
) -> ShellOutcome {
    let interpreter = shell_interpreter_name(command_line);
    let (language, sh_family) = match shell_language(command_line, custom_shells) {
        ShellLanguage::BuiltinShell(language) => (
            language,
            sh_family_dialect(interpreter).map(|dialect| ShFamilyShell {
                dialect,
                input: sh_family_shell_input(analyze_shell_invocation(
                    command_line,
                    command_origin,
                    argument_platform,
                )),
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
            origin,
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
