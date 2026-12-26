use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_project_model::EffectiveWorkingDirectory;
use actionlint_project_model::RepositoryFileMode;
use actionlint_project_model::RepositoryFileModes;
use actionlint_project_model::UnavailableRepositoryFileModes;
use actionlint_project_model::UndeterminedShell;
use actionlint_project_model::WorkspaceCheckout;
use actionlint_project_model::step_shells::PossibleStepShell;
use actionlint_project_model::step_shells::ScriptShell;
use actionlint_project_model::step_shells::ShellOptionGroup;
use actionlint_project_model::step_shells::ShellOptionState;
use actionlint_project_model::step_shells::UncheckedScriptShell;
use actionlint_project_model::step_shells::UnknownStepShell;
use actionlint_project_model::step_shells::UnsupportedShellInvocation;
use actionlint_project_model::step_shells::posix_shell_invocation;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::RunStep;
use actionlint_rule_analysis::subjects::RunStepView;
use actionlint_rule_analysis::subjects::StepSettings;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model_queries::RunnerPlatform;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;

pub struct ExecutableBit;

pub const SCRIPT_WITHOUT_EXECUTABLE_BIT: RuleCode =
    RuleCode::new("script-without-executable-bit", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

impl Rule for ExecutableBit {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "executable-bit",
        "Report repository scripts that a run step executes directly while Git records them without the executable bit",
        &[&SCRIPT_WITHOUT_EXECUTABLE_BIT],
    );

    fn check<'project>(
        &self,
        subject: &RunStepView<'project>,
        context: &RuleContext<'project, RunStep>,
        report: &mut Reporter,
    ) {
        let settings = context.inherited();
        let Some(Templated::Literal(script)) = &subject.run.script else {
            return;
        };
        let invocation = match first_script_invocation(&script.value) {
            FirstCommand::InvokesPath(invocation) => invocation,
            FirstCommand::InvokesPathWithUnparsedWords { word } => {
                report.report_unevaluated_place(
                    script.span,
                    unevaluated(
                        word,
                        "whose command line holds words the rule does not parse",
                    ),
                );
                return;
            }
            FirstCommand::Other => return,
        };
        let mut runs_the_script_as_a_program = false;
        for shell in &settings.possible_shells {
            match preconditions_hold(shell, settings, context) {
                Ok(()) => runs_the_script_as_a_program = true,
                Err(Unevaluated::RuleDoesNotApply) => {}
                Err(Unevaluated::WithReason(reason)) => {
                    report.report_unevaluated_place(
                        script.span,
                        unevaluated(invocation.word, &reason),
                    );
                }
            }
        }
        if !runs_the_script_as_a_program {
            return;
        }
        let directory = match settings.working_directory {
            EffectiveWorkingDirectory::Workspace => Vec::new(),
            EffectiveWorkingDirectory::Selected {
                directory: Templated::Literal(directory),
                ..
            } => match normalized_segments(&[], &directory.value) {
                Some(segments) => segments,
                None => return,
            },
            EffectiveWorkingDirectory::Selected { .. } => {
                report.report_unevaluated_place(
                    script.span,
                    unevaluated(
                        invocation.word,
                        "from a working directory written as an expression",
                    ),
                );
                return;
            }
            EffectiveWorkingDirectory::Undetermined => {
                report.report_unevaluated_place(
                    script.span,
                    unevaluated(
                        invocation.word,
                        "under run defaults written as an expression",
                    ),
                );
                return;
            }
        };
        let Some(path) = repository_path(&directory, invocation.word) else {
            return;
        };
        match context.project().repository_file_mode(&path) {
            Some(RepositoryFileMode::NonExecutableFile) => {}
            Some(
                RepositoryFileMode::ExecutableFile
                | RepositoryFileMode::SymbolicLink
                | RepositoryFileMode::Submodule,
            ) => return,
            None => {
                let reason = match context.project().repository_file_modes() {
                    RepositoryFileModes::RecordedByGit => return,
                    RepositoryFileModes::NotRecorded => "whose Git file mode was not recorded",
                    RepositoryFileModes::Unavailable(
                        UnavailableRepositoryFileModes::OutsideGitWorkingTree,
                    ) => "whose Git file mode is unknown outside a Git working tree",
                    RepositoryFileModes::Unavailable(
                        UnavailableRepositoryFileModes::GitUnavailable,
                    ) => "whose Git file mode is unknown without git",
                };
                report.report_unevaluated_place(script.span, unevaluated(invocation.word, reason));
                return;
            }
        }
        let span = context
            .scope()
            .document
            .source()
            .slice(script.span)
            .and_then(|source| word_span_in_source(source, script.span, &script.value, &invocation))
            .unwrap_or(script.span);
        report.report(
            &SCRIPT_WITHOUT_EXECUTABLE_BIT,
            span,
            DiagnosticWording::stating(format!(
                "script \"{path}\" isn't executable in Git, so this command can't start it"
            ))
            .with_help(format!(
                "run git update-index --chmod=+x -- \"{path}\", or call its interpreter"
            )),
        );
    }
}

fn undetermined_platform_reason(reason: UndeterminedRunnerPlatform) -> &'static str {
    match reason {
        UndeterminedRunnerPlatform::JobCallsAReusableWorkflow => {
            "in a job that calls a reusable workflow"
        }
        UndeterminedRunnerPlatform::JobWithoutRunsOn => "in a job without runs-on",
        UndeterminedRunnerPlatform::RunsOnFromAnExpression => {
            "in a job whose runs-on comes from an expression"
        }
        UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform => {
            "in a job whose runs-on labels name no known platform"
        }
        UndeterminedRunnerPlatform::RunsOnLabelsOfDifferentPlatforms => {
            "in a job whose runs-on labels name Windows and Linux or macOS"
        }
        UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller => {
            "in a composite action without a known caller"
        }
        UndeterminedRunnerPlatform::WorkflowDefaultsForEveryJob => {
            "under workflow defaults, which apply to the job of every platform"
        }
    }
}

fn unevaluated(word: &str, reason: &str) -> String {
    format!("cannot check the script \"{word}\", {reason}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Unevaluated {
    RuleDoesNotApply,
    WithReason(String),
}

/// Every bash or sh that reads the run block as a script file runs `./x.sh` through execve,
/// whatever options the shell itself started with, and the runner's own shell line carries options
/// of this kind.
///
/// A step with `shell: bash -euo pipefail {0}` ran, and its log shows the shell line
/// `shell: /usr/bin/bash -euo pipefail {0}`.
fn preconditions_hold(
    shell: &PossibleStepShell,
    settings: &StepSettings<'_>,
    context: &RuleContext<'_, RunStep>,
) -> Result<(), Unevaluated> {
    match settings.runner.platform {
        RunnerPlatform::MacOsOrLinux => {}
        RunnerPlatform::Windows => return Err(Unevaluated::RuleDoesNotApply),
        RunnerPlatform::Undetermined(reason) => {
            return Err(Unevaluated::WithReason(
                undetermined_platform_reason(reason).to_owned(),
            ));
        }
    }
    match posix_shell_invocation(shell) {
        ScriptShell::ReadsRunBlockAsScriptFile {
            shell_command_options,
            ..
        } => {
            if shell_command_options.settings().iter().any(|setting| {
                setting.group == ShellOptionGroup::Set
                    && setting.name == "noexec"
                    && setting.state == ShellOptionState::Enabled
            }) {
                return Err(Unevaluated::RuleDoesNotApply);
            }
        }
        ScriptShell::StopsBeforeTheScript
        | ScriptShell::Unchecked(
            UncheckedScriptShell::UnknownCommand(UnknownStepShell::Undetermined(
                UndeterminedShell::CompositeStepWithoutShell,
            ))
            | UncheckedScriptShell::UnsupportedInvocation {
                reason:
                    UnsupportedShellInvocation::UnrecognizedInterpreter
                    | UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(_),
                ..
            },
        ) => return Err(Unevaluated::RuleDoesNotApply),
        ScriptShell::Unchecked(UncheckedScriptShell::UnsupportedInvocation {
            command,
            reason: UnsupportedShellInvocation::UndeterminedArguments(_),
        }) => {
            return Err(Unevaluated::WithReason(format!(
                "under shell \"{command}\", whose arguments are undetermined"
            )));
        }
        ScriptShell::Unchecked(UncheckedScriptShell::UnknownCommand(
            UnknownStepShell::SelectedByExpression,
        )) => {
            return Err(Unevaluated::WithReason(
                "whose shell holds an expression".to_owned(),
            ));
        }
        ScriptShell::Unchecked(UncheckedScriptShell::UnknownCommand(
            UnknownStepShell::RunnerDefaultOnUndeterminedPlatform(reason),
        )) => {
            return Err(Unevaluated::WithReason(
                undetermined_platform_reason(reason).to_owned(),
            ));
        }
        ScriptShell::Unchecked(UncheckedScriptShell::UnknownCommand(
            UnknownStepShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression),
        )) => {
            return Err(Unevaluated::WithReason(
                "under run defaults written as an expression".to_owned(),
            ));
        }
        ScriptShell::Unchecked(UncheckedScriptShell::UnknownCommand(
            UnknownStepShell::DefaultInAnUndeterminedJobContainer,
        )) => {
            return Err(Unevaluated::WithReason(
                "in a job whose container image is an expression or missing".to_owned(),
            ));
        }
    }
    match context.preceding().workspace {
        WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository => {}
        WorkspaceCheckout::NothingCheckedOut => return Err(Unevaluated::RuleDoesNotApply),
        WorkspaceCheckout::Undetermined => {
            return Err(Unevaluated::WithReason(
                "whose checkout state before the step is undetermined".to_owned(),
            ));
        }
    }
    if settings.environment.may_alter_shell_startup() {
        return Err(Unevaluated::WithReason(
            "whose environment may run shell startup code".to_owned(),
        ));
    }
    Ok(())
}

fn repository_path(directory: &[String], script: &str) -> Option<String> {
    normalized_segments(directory, script).map(|segments| segments.join("/"))
}

fn normalized_segments(base: &[String], relative: &str) -> Option<Vec<String>> {
    if relative.starts_with(['/', '~']) {
        return None;
    }
    let mut segments = base.to_vec();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name.to_owned()),
        }
    }
    Some(segments)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScriptInvocation<'script> {
    word: &'script str,
    line_index: usize,
}

const SHELL_COMMANDS_WITHOUT_EFFECT: &[&str] = &["echo", ":", "true"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum FirstCommand<'script> {
    InvokesPath(ScriptInvocation<'script>),
    InvokesPathWithUnparsedWords { word: &'script str },
    Other,
}

fn first_script_invocation(script: &str) -> FirstCommand<'_> {
    for (line_index, line) in script.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let first = line
            .split_once(|character: char| character.is_ascii_whitespace())
            .map_or(line, |(first, _)| first);
        let invokes_path = is_plain_shell_word(first)
            && first.contains('/')
            && !first.starts_with('-')
            && !first.contains('=');
        if !line.split_ascii_whitespace().all(is_plain_shell_word) {
            return if invokes_path {
                FirstCommand::InvokesPathWithUnparsedWords { word: first }
            } else {
                FirstCommand::Other
            };
        }
        if SHELL_COMMANDS_WITHOUT_EFFECT.contains(&first) {
            continue;
        }
        return if invokes_path {
            FirstCommand::InvokesPath(ScriptInvocation {
                word: first,
                line_index,
            })
        } else {
            FirstCommand::Other
        };
    }
    FirstCommand::Other
}

fn is_plain_shell_word(word: &str) -> bool {
    word.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._/:=,+@%-".contains(&byte))
}

fn word_span_in_source(
    source: &str,
    scalar_span: Span,
    script: &str,
    invocation: &ScriptInvocation<'_>,
) -> Option<Span> {
    let mut cursor = 0;
    for (line_index, line) in script.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let found = cursor + source.get(cursor..)?.find(line)?;
        if line_index == invocation.line_index {
            let start = scalar_span.start().to_usize() + found;
            let end = start + invocation.word.len();
            return Span::new(ByteOffset::from_usize(start)?, ByteOffset::from_usize(end)?);
        }
        cursor = found + line.len();
    }
    None
}
