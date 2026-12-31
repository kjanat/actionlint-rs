use std::rc::Rc;

use actionlint_expressions::string_alternatives::template_string_alternatives;
use actionlint_workflow::model::EmbeddedExpression;
use actionlint_workflow::model::InterpolatedSegment;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::RawValueKind;
use actionlint_workflow::model::ScalarValue;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model_queries::RunnerHosting;
use actionlint_workflow::model_queries::RunnerKnowledge;
use actionlint_workflow::model_queries::RunnerOperatingSystem;
use actionlint_workflow::model_queries::RunnerPlatform;
use actionlint_workflow::model_queries::ScheduledJobRunner;
use actionlint_workflow::model_queries::UndeterminedRunnerPlatform;
use actionlint_workflow::model_queries::matrix_key_name;

use crate::matrices::MatrixOfJob;
use crate::settings::DefaultShell;
use crate::settings::EffectiveShell;
use crate::settings::SettingOrigin;
use crate::settings::UndeterminedShell;
use crate::shells::invocation::ShellArgumentPlatform;
use crate::shells::invocation::ShellCommandOrigin;
use crate::shells::invocation::ShellInvocation;
use crate::shells::invocation::UnsupportedShellInvocation;
use crate::shells::invocation::analyze_shell_invocation;
use crate::shells::languages::CustomShells;
use crate::shells::languages::ShellLanguage;
use crate::shells::languages::program_is_built_in_shell_name_in_other_case;
use crate::shells::languages::shell_language;

const MAXIMUM_COMMAND_LINES: usize = 32;

const DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS: &str = "bash";
const DEFAULT_SHELL_COMMAND_ON_WINDOWS: &str = "pwsh";
const DEFAULT_SHELL_COMMAND_ON_WINDOWS_WITHOUT_PWSH: &str = "powershell";
const DEFAULT_SHELL_COMMAND_IN_JOB_CONTAINER: &str = "sh";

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
    pub program_lookup: ShellProgramLookup,
}

/// How the runner finds the program of a shell on its `PATH`.
///
/// A Linux runner failed a step with `shell: BASH` with "BASH: command not found".
///
/// - [run 51735185031][uppercase-bash]
/// - the lookup of the name as written: [`WhichUtil.cs`, line 98][lookup]
/// - the same lookup for a shell with arguments: [`ScriptHandler.cs`, lines 224 to 227][split]
///
/// [uppercase-bash]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185031
/// [lookup]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Sdk/Util/WhichUtil.cs#L98
/// [split]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/Handlers/ScriptHandler.cs#L224-L227
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellProgramLookup {
    AsWritten,
    IgnoringCaseOrUnmeasured,
}

impl ShellProgramLookup {
    pub(crate) fn of(operating_system: RunnerOperatingSystem, default_shell: DefaultShell) -> Self {
        match (operating_system, default_shell) {
            (
                RunnerOperatingSystem::Linux | RunnerOperatingSystem::LinuxWithoutDockerDaemon,
                DefaultShell::OfTheRunner { .. },
            ) => Self::AsWritten,
            (
                RunnerOperatingSystem::Linux | RunnerOperatingSystem::LinuxWithoutDockerDaemon,
                DefaultShell::OfTheJobContainer | DefaultShell::OfTheRunnerOrTheJobContainer,
            )
            | (
                RunnerOperatingSystem::MacOs
                | RunnerOperatingSystem::Windows
                | RunnerOperatingSystem::Undetermined,
                _,
            ) => Self::IgnoringCaseOrUnmeasured,
        }
    }

    pub fn misses_the_program_of(self, command_line: &str) -> bool {
        self == Self::AsWritten && program_is_built_in_shell_name_in_other_case(command_line)
    }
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
    DefaultInAnUndeterminedJobContainer,
    Undetermined(UndeterminedShell),
}

/// Where the step of a shell stands, which decides what an empty shell means.
#[derive(Debug, Clone, Copy)]
pub enum StepShellPlace<'matrix, 'project> {
    JobStep {
        matrix: &'matrix MatrixOfJob<'project>,
    },
    ScheduledJobStep {
        runner: &'matrix ScheduledJobRunner<'project>,
    },
    CompositeActionStep {
        default_shell: DefaultShell,
    },
}

impl StepShellCommandLine {
    pub fn language<'shells>(
        &self,
        custom_shells: &'shells CustomShells,
    ) -> ShellLanguage<'shells> {
        let language = shell_language(&self.text, custom_shells);
        if matches!(language, ShellLanguage::BuiltinShell(_))
            && self.program_lookup.misses_the_program_of(&self.text)
        {
            ShellLanguage::UnknownCustomShell
        } else {
            language
        }
    }

    pub fn invocation(&self) -> ShellInvocation {
        if self.program_lookup.misses_the_program_of(&self.text) {
            return ShellInvocation::Unsupported(
                UnsupportedShellInvocation::UnrecognizedInterpreter,
            );
        }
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
/// A composite step with an empty shell runs under the default shell of the place where the
/// calling job runs. The run defaults of that job stay out of it.
///
/// - an empty text on Linux gave `bash -e {0}`: [run 51732678392][empty-on-linux]
/// - an empty text on Windows gave pwsh: [run 51735185094][empty-on-windows]
/// - an empty text in a job container gave `sh -e {0}`: [run 51735184915][empty-in-a-container]
/// - `shell: ''` gave `bash -e {0}`: [run 51735184906][empty-literal]
///
/// A job whose run defaults give an empty shell fails before its first step, so an empty text
/// there adds no shell to the list.
///
/// [from-matrix]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678376
/// [between-text]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678530
/// [logical]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678302
/// [empty-on-linux]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678392
/// [empty-on-windows]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185094
/// [empty-in-a-container]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184915
/// [empty-literal]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184906
pub fn possible_step_shells(
    shell: EffectiveShell<'_>,
    runner_platform: RunnerPlatform,
    program_lookup: ShellProgramLookup,
    place: StepShellPlace<'_, '_>,
) -> Vec<PossibleStepShell> {
    let (selection, origin) = match shell {
        EffectiveShell::Selected { selection, origin } => (selection, origin),
        EffectiveShell::Default(default_shell) => {
            return possible_default_shells(default_shell, program_lookup);
        }
        EffectiveShell::Undetermined(reason) => {
            return vec![PossibleStepShell::Unknown(UnknownStepShell::Undetermined(
                reason,
            ))];
        }
    };
    let command_lines = match place {
        StepShellPlace::JobStep { matrix } => possible_command_lines(selection, Some(matrix)),
        StepShellPlace::CompositeActionStep { .. } => possible_command_lines(selection, None),
        StepShellPlace::ScheduledJobStep { runner } => {
            Rc::new(command_lines_with(selection, |expression| {
                template_string_alternatives(&expression.text).or_else(|| {
                    let key = matrix_key_name(&expression.expression)?;
                    let (_, value) = runner
                        .matrix_combination
                        .iter()
                        .find(|(name, _)| *name == key)?;
                    let RawValueKind::Scalar(ScalarValue::String(text)) = &value.kind else {
                        return None;
                    };
                    Some(vec![text.clone()])
                })
            }))
        }
    };
    let Some(command_lines) = command_lines.as_ref() else {
        return vec![PossibleStepShell::Unknown(
            UnknownStepShell::SelectedByExpression,
        )];
    };
    command_lines
        .iter()
        .flat_map(|text| match (text.is_empty(), place, origin) {
            (true, StepShellPlace::CompositeActionStep { default_shell }, _) => {
                possible_default_shells(default_shell, program_lookup)
            }
            (
                true,
                StepShellPlace::JobStep { .. } | StepShellPlace::ScheduledJobStep { .. },
                SettingOrigin::JobDefaults,
            ) => Vec::new(),
            (true, StepShellPlace::JobStep { .. } | StepShellPlace::ScheduledJobStep { .. }, _)
            | (false, _, _) => {
                vec![PossibleStepShell::Command(StepShellCommandLine {
                    text: text.clone(),
                    origin: StepShellOrigin::Selected(origin),
                    argument_platform: shell_argument_platform(runner_platform),
                    program_lookup,
                })]
            }
        })
        .collect()
}

/// Resolve a shell against the same matrix row that selected this runner.
pub fn possible_shells_on_runner(
    shell: EffectiveShell<'_>,
    runner: RunnerKnowledge,
    scheduled: &ScheduledJobRunner<'_>,
    job: &actionlint_workflow::model::Job,
    composite: bool,
) -> Vec<PossibleStepShell> {
    let default = match crate::settings::default_shell_of_job(job) {
        DefaultShell::OfTheRunner { .. } => DefaultShell::OfTheRunner { runner },
        DefaultShell::OfTheJobContainer => DefaultShell::OfTheJobContainer,
        DefaultShell::OfTheRunnerOrTheJobContainer => DefaultShell::OfTheRunnerOrTheJobContainer,
    };
    let shell = if let EffectiveShell::Default(DefaultShell::OfTheRunner { .. }) = shell {
        EffectiveShell::Default(default)
    } else {
        shell
    };
    possible_step_shells(
        shell,
        runner.platform,
        ShellProgramLookup::of(scheduled.operating_system(), default),
        if composite {
            StepShellPlace::CompositeActionStep {
                default_shell: default,
            }
        } else {
            StepShellPlace::ScheduledJobStep { runner: scheduled }
        },
    )
}

/// The runner runs a script without a shell through bash on Linux and macOS. On Windows it takes
/// pwsh, and Windows PowerShell when it finds no pwsh. The GitHub-hosted image
/// `windows-2025-vs2026` has pwsh.
///
/// - bash: [`ScriptHandler.cs`, line 201][default-shell]
/// - pwsh, then Windows PowerShell: [`ScriptHandler.cs`, lines 190 to 197][windows-default-shell]
/// - Linux: [run 51732678334][on-linux]
/// - macOS: [run 51735185188][on-macos]
/// - Windows: [run 51732678218][on-windows]
/// - Windows after a step renamed `pwsh.exe`: [run 51732678484][on-windows-without-pwsh]
///
/// [default-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L201
/// [windows-default-shell]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/ScriptHandler.cs#L190-L197
/// [on-linux]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678334
/// [on-macos]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185188
/// [on-windows]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678218
/// [on-windows-without-pwsh]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678484
fn possible_default_shells(
    default_shell: DefaultShell,
    program_lookup: ShellProgramLookup,
) -> Vec<PossibleStepShell> {
    let (command_lines, origin, argument_platform): (&[&str], _, _) = match default_shell {
        DefaultShell::OfTheRunner { runner } => {
            let command_lines: &[&str] = match (runner.platform, runner.hosting) {
                (RunnerPlatform::MacOsOrLinux, _) => &[DEFAULT_SHELL_COMMAND_ON_LINUX_AND_MACOS],
                (RunnerPlatform::Windows, RunnerHosting::GitHubHosted) => {
                    &[DEFAULT_SHELL_COMMAND_ON_WINDOWS]
                }
                (
                    RunnerPlatform::Windows,
                    RunnerHosting::SelfHosted | RunnerHosting::Undetermined,
                ) => &[
                    DEFAULT_SHELL_COMMAND_ON_WINDOWS,
                    DEFAULT_SHELL_COMMAND_ON_WINDOWS_WITHOUT_PWSH,
                ],
                (RunnerPlatform::Undetermined(reason), _) => {
                    return vec![PossibleStepShell::Unknown(
                        UnknownStepShell::RunnerDefaultOnUndeterminedPlatform(reason),
                    )];
                }
            };
            (
                command_lines,
                StepShellOrigin::RunnerDefault,
                shell_argument_platform(runner.platform),
            )
        }
        DefaultShell::OfTheJobContainer => (
            &[DEFAULT_SHELL_COMMAND_IN_JOB_CONTAINER],
            StepShellOrigin::JobContainerDefault,
            ShellArgumentPlatform::Unix,
        ),
        DefaultShell::OfTheRunnerOrTheJobContainer => {
            return vec![PossibleStepShell::Unknown(
                UnknownStepShell::DefaultInAnUndeterminedJobContainer,
            )];
        }
    };
    command_lines
        .iter()
        .map(|text| {
            PossibleStepShell::Command(StepShellCommandLine {
                text: (*text).to_owned(),
                origin,
                argument_platform,
                program_lookup,
            })
        })
        .collect()
}

/// The `defaults.run.shell` of a job whose matrix gives it the empty text in a combination.
///
/// ```yaml
/// strategy: {matrix: {shell: ['']}}
/// defaults: {run: {shell: '${{ matrix.shell }}'}}
/// ```
///
/// The job failed at "Set up job" with "Unexpected value ''" at the shell.
///
/// - [run 51732678213][empty-from-matrix]
///
/// [empty-from-matrix]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678213
pub fn default_shell_that_the_matrix_of_the_job_leaves_empty<'project>(
    matrix: &MatrixOfJob<'project>,
) -> Option<&'project Templated<String>> {
    let shell = default_shell_from_the_matrix_of_the_job(matrix)?;
    shell
        .command_lines
        .iter()
        .any(String::is_empty)
        .then_some(shell.selection)
}

/// A `defaults.run.shell` with a matrix key in it, and the text it has in each combination.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixDefaultShell<'project> {
    pub selection: &'project Templated<String>,
    pub command_lines: Vec<String>,
}

/// The shell that the matrix of a job gives to its `defaults.run.shell`.
///
/// `None` for a shell with an expression whose value the matrix leaves open, such as
/// `${{ inputs.debug && 'BASH' || 'bash' }}`. A run may never use one of its two texts.
pub fn default_shell_from_the_matrix_of_the_job<'project>(
    matrix: &MatrixOfJob<'project>,
) -> Option<MatrixDefaultShell<'project>> {
    let JobKind::StepRunning(step_running) = &matrix.job().kind else {
        return None;
    };
    let run = step_running.defaults.as_ref()?.run.as_ref()?.literal()?;
    let selection = run.shell.as_ref()?;
    let expressions = expressions_in(selection);
    let holds_a_matrix_key = expressions
        .iter()
        .any(|expression| matrix_key_name(&expression.expression).is_some());
    let the_matrix_decides_its_text = expressions.iter().all(|expression| {
        matrix_key_name(&expression.expression).is_some()
            || template_string_alternatives(&expression.text)
                .is_some_and(|alternatives| alternatives.len() == 1)
    });
    if !(holds_a_matrix_key && the_matrix_decides_its_text) {
        return None;
    }
    Some(MatrixDefaultShell {
        selection,
        command_lines: possible_command_lines(selection, Some(matrix))
            .as_ref()
            .clone()?,
    })
}

pub fn shell_argument_platform(platform: RunnerPlatform) -> ShellArgumentPlatform {
    match platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined(_) => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    }
}

fn possible_command_lines(
    selection: &Templated<String>,
    matrix: Option<&MatrixOfJob<'_>>,
) -> Rc<Option<Vec<String>>> {
    if let Templated::Literal(literal) = selection {
        return Rc::new(Some(vec![literal.value.clone()]));
    }
    let Some(matrix) = matrix else {
        return Rc::new(command_lines_without_matrix(selection));
    };
    matrix.command_lines_of_shell(selection.span(), || {
        if matrix
            .combinations()
            .is_some_and(|combinations| !combinations.is_empty())
        {
            command_lines_in_combinations(selection, matrix)
        } else {
            command_lines_from_key_values(selection, matrix)
        }
    })
}

fn command_lines_without_matrix(selection: &Templated<String>) -> Option<Vec<String>> {
    command_lines_with(selection, |expression| {
        template_string_alternatives(&expression.text)
    })
}

fn command_lines_in_combinations(
    selection: &Templated<String>,
    matrix: &MatrixOfJob<'_>,
) -> Option<Vec<String>> {
    let keys = matrix_keys_in(selection);
    let mut command_lines = DifferentCommandLines::default();
    for texts in matrix.texts_in_combinations(&keys).as_ref().as_ref()? {
        command_lines.add_each(command_lines_with(selection, |expression| {
            template_string_alternatives(&expression.text).or_else(|| {
                let key = matrix_key_name(&expression.expression)?;
                let position = keys.iter().position(|known| *known == key)?;
                Some(vec![texts.get(position)?.clone()])
            })
        })?)?;
    }
    Some(command_lines.0)
}

/// The command lines of a matrix without known combinations, in which one key at most has several
/// values.
fn command_lines_from_key_values(
    selection: &Templated<String>,
    matrix: &MatrixOfJob<'_>,
) -> Option<Vec<String>> {
    let mut varying_key = None;
    for key in matrix_keys_in(selection) {
        let texts = matrix.texts_of_key(&key);
        if texts.as_ref().as_ref()?.lists_several_values && varying_key.replace(key).is_some() {
            return None;
        }
    }
    let texts_of = |expression: &EmbeddedExpression| {
        let texts = matrix.texts_of_key(&matrix_key_name(&expression.expression)?);
        Some(texts.as_ref().as_ref()?.distinct_texts.clone())
    };
    let Some(varying_key) = varying_key else {
        return command_lines_with(selection, |expression| {
            template_string_alternatives(&expression.text).or_else(|| texts_of(expression))
        });
    };
    let mut command_lines = DifferentCommandLines::default();
    let varying_texts = matrix.texts_of_key(&varying_key);
    for text in &varying_texts.as_ref().as_ref()?.distinct_texts {
        command_lines.add_each(command_lines_with(selection, |expression| {
            template_string_alternatives(&expression.text).or_else(|| {
                if matrix_key_name(&expression.expression).as_ref() == Some(&varying_key) {
                    Some(vec![text.clone()])
                } else {
                    texts_of(expression)
                }
            })
        })?)?;
    }
    Some(command_lines.0)
}

/// At most [`MAXIMUM_COMMAND_LINES`] command lines, each once.
#[derive(Default)]
struct DifferentCommandLines(Vec<String>);

impl DifferentCommandLines {
    /// `None` when there are too many.
    fn add_each(&mut self, command_lines: Vec<String>) -> Option<()> {
        for command_line in command_lines {
            if self.0.contains(&command_line) {
                continue;
            }
            if self.0.len() == MAXIMUM_COMMAND_LINES {
                return None;
            }
            self.0.push(command_line);
        }
        Some(())
    }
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

fn expressions_in(selection: &Templated<String>) -> Vec<&EmbeddedExpression> {
    match selection {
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
    }
}

fn matrix_keys_in(selection: &Templated<String>) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for key in expressions_in(selection)
        .into_iter()
        .filter_map(|expression| matrix_key_name(&expression.expression))
    {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}
