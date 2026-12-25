use actionlint_github_actions_expressions::string_alternatives::template_string_alternatives;
use actionlint_workflow_documents::model::{
    EmbeddedExpression, InterpolatedSegment, Job, RawValue, RawValueKind, ScalarValue, Templated,
};
use actionlint_workflow_documents::model_queries::{
    MatrixDomains, MatrixKeyDomain, MatrixKeyPresence, MatrixKeyValues, RunnerPlatform,
    UndeterminedRunnerPlatform, matrix_combinations_of, matrix_domains_of, matrix_key_name,
};

use crate::step_shells::shell_invocation::{
    ShellArgumentPlatform, ShellCommandOrigin, ShellInvocation, analyze_shell_invocation,
};
use crate::step_site_settings::{EffectiveShell, SettingOrigin, UndeterminedShell};

const MAXIMUM_COMMAND_LINES: usize = 32;

const DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS: &str = "bash";
const DEFAULT_SHELL_COMMAND_ON_WINDOWS: &str = "pwsh";
const DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER: &str = "sh";

/// One shell under which GitHub can run the script of a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PossibleStepShell {
    Command(StepShellCommandLine),
    Unknown(UnknownStepShell),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepShellCommandLine {
    pub text: String,
    pub origin: StepShellOrigin,
    pub argument_platform: ShellArgumentPlatform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepShellOrigin {
    Selected(SettingOrigin),
    RunnerDefault,
    JobContainerDefault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnknownStepShell {
    SelectedByExpression,
    RunnerDefaultOnUndeterminedPlatform(UndeterminedRunnerPlatform),
    Undetermined(UndeterminedShell),
}

impl StepShellCommandLine {
    pub fn invocation(&self) -> ShellInvocation {
        let origin = match self.origin {
            StepShellOrigin::Selected(_) => ShellCommandOrigin::Selected,
            StepShellOrigin::RunnerDefault | StepShellOrigin::JobContainerDefault => {
                ShellCommandOrigin::RunnerDefault
            }
        };
        analyze_shell_invocation(&self.text, origin, self.argument_platform)
    }
}

/// GitHub runs each value of a shell expression like the same text written as the shell.
///
/// ```yaml
/// strategy: {matrix: {shell: [bash, sh, 'bash -x {0}']}}
/// defaults: {run: {shell: '${{ matrix.shell }}'}}
/// ```
///
/// The three jobs ran their step under `bash --noprofile --norc -e -o pipefail {0}`, `sh -e {0}`
/// and `bash -x {0}`.
///
/// - a shell from a matrix: [run 51732678376][from-matrix]
/// - a matrix value between text: [run 51732678530][between-text]
/// - a composite step with `${{ inputs.posix == 'true' && 'sh' || 'bash' }}`:
///   [run 51732678302][logical]
///
/// [from-matrix]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678376
/// [between-text]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678530
/// [logical]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678302
pub fn possible_step_shells(
    shell: EffectiveShell<'_>,
    runner_platform: RunnerPlatform,
    job: Option<&Job>,
) -> Vec<PossibleStepShell> {
    let command = |text: &str, origin, argument_platform| {
        PossibleStepShell::Command(StepShellCommandLine {
            text: text.to_owned(),
            origin,
            argument_platform,
        })
    };
    let argument_platform = shell_argument_platform(runner_platform);
    match shell {
        EffectiveShell::Selected { selection, origin } => {
            match possible_command_lines(selection, job) {
                Some(command_lines) => command_lines
                    .iter()
                    .map(|text| command(text, StepShellOrigin::Selected(origin), argument_platform))
                    .collect(),
                None => vec![PossibleStepShell::Unknown(
                    UnknownStepShell::SelectedByExpression,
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
        } => vec![command(
            DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS,
            StepShellOrigin::RunnerDefault,
            argument_platform,
        )],
        // The runner runs a script without a shell through pwsh on Windows.
        //
        // - [`ScriptHandler.cs`, line 190][windows-default-shell]
        //
        // [windows-default-shell]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/ScriptHandler.cs#L190
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows,
        } => vec![command(
            DEFAULT_SHELL_COMMAND_ON_WINDOWS,
            StepShellOrigin::RunnerDefault,
            argument_platform,
        )],
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Undetermined(reason),
        } => vec![PossibleStepShell::Unknown(
            UnknownStepShell::RunnerDefaultOnUndeterminedPlatform(reason),
        )],
        EffectiveShell::JobContainerDefault => vec![command(
            DEFAULT_SHELL_COMMAND_IN_A_JOB_CONTAINER,
            StepShellOrigin::JobContainerDefault,
            ShellArgumentPlatform::Unix,
        )],
        EffectiveShell::Undetermined(reason) => vec![PossibleStepShell::Unknown(
            UnknownStepShell::Undetermined(reason),
        )],
    }
}

pub fn shell_argument_platform(platform: RunnerPlatform) -> ShellArgumentPlatform {
    match platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined(_) => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    }
}

fn possible_command_lines(selection: &Templated<String>, job: Option<&Job>) -> Option<Vec<String>> {
    if let Templated::Literal(literal) = selection {
        return Some(vec![literal.value.clone()]);
    }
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
                template_string_alternatives(&expression.text).or_else(|| {
                    matrix_key_outcomes(&matrix_key_name(&expression.expression)?, job?)
                })
            });
        };
        let mut command_lines: Vec<String> = Vec::new();
        for value in matrix_key_outcomes(varying_key, job?)? {
            let with_this_value = command_lines_with(selection, |expression| {
                template_string_alternatives(&expression.text).or_else(|| {
                    let key = matrix_key_name(&expression.expression)?;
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
                if command_lines.len() == MAXIMUM_COMMAND_LINES {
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
                let key = matrix_key_name(&expression.expression)?;
                let (_, value) = combination.iter().find(|(name, _)| *name == key)?;
                Some(vec![string_value(value)?])
            })
        })?;
        for command_line in in_combination {
            if command_lines.contains(&command_line) {
                continue;
            }
            if command_lines.len() == MAXIMUM_COMMAND_LINES {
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
                if extended.len() == MAXIMUM_COMMAND_LINES {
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
        .filter_map(|expression| matrix_key_name(&expression.expression))
    {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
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
