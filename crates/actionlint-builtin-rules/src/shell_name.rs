use std::collections::BTreeSet;
use std::ops::Range;

use crate::source_text_edits::{
    close_spelling_rename, report_with_fix_when_available, verbatim_scalar_replacement,
};
use actionlint_diagnostic::{DiagnosticWording, GithubRejection, Severity};
use actionlint_project_model::step_shells::{
    InvalidShellArgument, InvalidShellArguments, ShellCommandOrigin, ShellDialect, ShellInvocation,
    ShellOptionGroup, analyze_shell_invocation, default_shell_from_the_matrix_of_the_job,
    shell_argument_platform,
};
use actionlint_rule_analysis::rule_interface::{
    ProposedFix, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, ScopeOwner,
};
use actionlint_rule_analysis::subjects::{ShellSelection, ShellSelectionSite, ShellSelectionView};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_documents::model::{Spanned, Templated};
use actionlint_workflow_documents::model_queries::RunnerPlatform;

pub struct ShellName;

pub const UNKNOWN_SHELL_NAME: RuleCode = RuleCode::new("unknown-shell-name", Severity::Error)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER: RuleCode = RuleCode::new(
    "shell-arguments-without-script-placeholder",
    Severity::Error,
)
.rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const UNKNOWN_SHELL_OPTION: RuleCode = RuleCode::new("unknown-shell-option", Severity::Error)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const INVALID_SHELL_OPTION_VALUE: RuleCode =
    RuleCode::new("invalid-shell-option-value", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const MISSING_SHELL_OPTION_VALUE: RuleCode =
    RuleCode::new("missing-shell-option-value", Severity::Error);

pub const SHELL_OPTION_WITHOUT_ITS_FILE_NAME: RuleCode =
    RuleCode::new("shell-option-without-its-file-name", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const LONG_SHELL_OPTION_AFTER_SHORT_OPTION: RuleCode =
    RuleCode::new("long-shell-option-after-short-option", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

const SCRIPT_PATH_PLACEHOLDER: &str = "{0}";

/// The built-in names follow `_defaultArguments` in the runner, and the platform split follows
/// `getAvailableShellNames` in actionlint. That list leaves `sh` out on Windows, where a step of an
/// action with `shell: sh` ran `C:\Program Files\Git\bin\sh.EXE` and succeeded.
///
/// - `_defaultArguments`: [`ScriptHandlerHelpers.cs`, line 13][default-arguments]
/// - `getAvailableShellNames`: [`shell_validation.go`, line 75][available-shell-names]
/// - `sh` on the image `windows-2025-vs2026`: [run 51182310311][sh-on-windows], step "Check system
///   dependencies" of the [action][action-with-sh]
///
/// [sh-on-windows]: https://github.com/codecov/codecov-action/actions/runs/51182310311/job/158079684208
/// [action-with-sh]: https://github.com/codecov/codecov-action/blob/84b928902c8a96b3233d9019a0c1384c2a593d32/action.yml#L182-L183
/// [default-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L13
/// [available-shell-names]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/shell_validation.go#L75
const EVERY_BUILT_IN_SHELL: &[&str] = &["bash", "cmd", "powershell", "pwsh", "python", "sh"];
const SHELLS_ON_MAC_OS_OR_LINUX: &[&str] = &["bash", "pwsh", "python", "sh"];

impl Rule for ShellName {
    type Subject = ShellSelection;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "shell-name",
        "Validate shells chosen for run steps against the runner's built-in shells",
        &[
            &UNKNOWN_SHELL_NAME,
            &SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER,
            &UNKNOWN_SHELL_OPTION,
            &INVALID_SHELL_OPTION_VALUE,
            &MISSING_SHELL_OPTION_VALUE,
            &SHELL_OPTION_WITHOUT_ITS_FILE_NAME,
            &LONG_SHELL_OPTION_AFTER_SHORT_OPTION,
        ],
    );

    fn check<'project>(
        &self,
        subject: &ShellSelectionView<'project>,
        context: &RuleContext<'project, ShellSelection>,
        report: &mut Reporter,
    ) {
        let Templated::Literal(selection) = subject.selection else {
            report_programs_from_the_matrix_that_the_runner_misses(subject, context, report);
            return;
        };
        let text = selection.value.as_str();
        if text.is_empty() {
            return;
        }
        // The runner splits the shell at its first space and rejects arguments without `{0}`.
        //
        // - the split: [`ScriptHandlerHelpers.cs`, line 72][split-shell]
        // - the rejection: [`ScriptHandler.cs`, line 245][reject-arguments]
        //
        // [split-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L72
        // [reject-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L245
        let (command, arguments) = text.split_once(' ').unwrap_or((text, ""));
        if context
            .inherited()
            .program_lookup
            .misses_the_program_of(text)
        {
            let program_span = source_span_of_command_bytes(
                context.scope().document.source().slice(selection.span),
                selection,
                0..command.len(),
            );
            let help = match shell_of_linux_in_another_case(command) {
                Some(name) => format!("write {name}"),
                None => shells_to_use_instead(SHELLS_ON_MAC_OS_OR_LINUX),
            };
            report_with_fix_when_available(
                report,
                &UNKNOWN_SHELL_NAME,
                program_span,
                DiagnosticWording::stating(format!(
                    "a Linux runner finds no program \"{command}\" and fails the step"
                ))
                .with_help(help),
                close_spelling_rename(
                    context,
                    program_span,
                    command,
                    SHELLS_ON_MAC_OS_OR_LINUX.iter().copied(),
                ),
            );
            return;
        }
        let arguments = arguments.trim_start();
        if !arguments.is_empty() {
            if !arguments.contains(SCRIPT_PATH_PLACEHOLDER) {
                report.report(
                    &SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER,
                    selection.span,
                    format!(
                        "shell \"{text}\" passes arguments to \"{command}\" without \
                         {SCRIPT_PATH_PLACEHOLDER}, the placeholder for the script path"
                    ),
                );
                return;
            }
            let platform = shell_argument_platform(context.inherited().runner.platform);
            match analyze_shell_invocation(text, ShellCommandOrigin::Selected, platform) {
                ShellInvocation::StopsBeforeTheScript(invalid) => {
                    let span = source_span_of_command_bytes(
                        context.scope().document.source().slice(selection.span),
                        selection,
                        invalid.byte_range_in_command.clone(),
                    );
                    let (code, wording) = invalid_arguments_wording(&invalid);
                    let fix = invalid_arguments_fix(context, span, &invalid.problem);
                    report_with_fix_when_available(report, code, span, wording, fix);
                }
                ShellInvocation::ReadsRunBlockAsScriptFile { .. }
                | ShellInvocation::Unsupported(_) => {}
            }
            return;
        }
        let platform = context.inherited().runner.platform;
        let available = shells_on(platform);
        if available.contains(&command.to_ascii_lowercase().as_str()) {
            return;
        }
        let platform_clause = match platform {
            RunnerPlatform::MacOsOrLinux => " on macOS or Linux",
            RunnerPlatform::Windows => " on Windows",
            RunnerPlatform::Undetermined(_) => "",
        };
        let fix = close_spelling_rename(context, selection.span, text, available.iter().copied());
        report_with_fix_when_available(
            report,
            &UNKNOWN_SHELL_NAME,
            selection.span,
            DiagnosticWording::stating(format!(
                "shell \"{text}\" is not a built-in shell{platform_clause}"
            ))
            .with_help(shells_to_use_instead(available)),
            fix,
        );
    }
}

/// GitHub runs a value of a matrix shell like the same text written as the shell, and a Linux
/// runner failed a step under `BASH`.
///
/// - a shell from a matrix: [run 51732678376][from-matrix]
/// - `BASH` on a Linux runner: [run 51735185031][uppercase-bash]
///
/// [from-matrix]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678376
/// [uppercase-bash]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185031
fn report_programs_from_the_matrix_that_the_runner_misses(
    subject: &ShellSelectionView<'_>,
    context: &RuleContext<'_, ShellSelection>,
    report: &mut Reporter,
) {
    let (ShellSelectionSite::JobDefaults, ScopeOwner::Job { job, .. }) =
        (subject.site, context.scope().owner)
    else {
        return;
    };
    let Some(shell) = default_shell_from_the_matrix_of_the_job(&context.matrix_of_job(job)) else {
        return;
    };
    let program_lookup = context.inherited().program_lookup;
    let missing_programs: BTreeSet<&str> = shell
        .command_lines
        .iter()
        .filter(|command_line| program_lookup.misses_the_program_of(command_line))
        .map(|command_line| {
            command_line
                .split_once(' ')
                .map_or(command_line.as_str(), |(program, _)| program)
        })
        .collect();
    for program in missing_programs {
        report.report(
            &UNKNOWN_SHELL_NAME,
            subject.selection.span(),
            DiagnosticWording::stating(format!(
                "for a matrix combination, a Linux runner finds no program \"{program}\" and fails the step"
            ))
            .with_help(match shell_of_linux_in_another_case(program) {
                Some(name) => format!("write {name} in the matrix"),
                None => shells_to_use_instead(SHELLS_ON_MAC_OS_OR_LINUX),
            }),
        );
    }
}

fn shell_of_linux_in_another_case(program: &str) -> Option<&'static str> {
    SHELLS_ON_MAC_OS_OR_LINUX
        .iter()
        .copied()
        .find(|name| name.eq_ignore_ascii_case(program))
}

fn invalid_arguments_fix(
    context: &RuleContext<'_, ShellSelection>,
    span: Span,
    problem: &InvalidShellArgument,
) -> Option<ProposedFix> {
    let (written, replacement, close) = match problem {
        InvalidShellArgument::UnknownLongOption { written, closest } => {
            let close = (*closest)?;
            let option_name = written.trim_start_matches('-');
            let dashes = written.get(..written.len() - option_name.len())?;
            (written, format!("{dashes}{}", close.candidate), close)
        }
        InvalidShellArgument::InvalidOptionValue { value, closest, .. } => {
            let close = (*closest)?;
            (value, close.candidate.to_owned(), close)
        }
        InvalidShellArgument::UnknownShortOption { .. }
        | InvalidShellArgument::MissingOptionNameListsTheOptions { .. }
        | InvalidShellArgument::MissingFileName { .. }
        | InvalidShellArgument::LongOptionAfterShortOption { .. } => return None,
    };
    let edit = verbatim_scalar_replacement(context, span, written, replacement.clone())?;
    Some(ProposedFix {
        title: format!("Rename \"{written}\" to \"{replacement}\""),
        applicability: close.difference.rename_applicability(),
        edits: vec![edit],
    })
}

fn shells_on(platform: RunnerPlatform) -> &'static [&'static str] {
    match platform {
        RunnerPlatform::MacOsOrLinux => SHELLS_ON_MAC_OS_OR_LINUX,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined(_) => EVERY_BUILT_IN_SHELL,
    }
}

fn invalid_arguments_wording(
    invalid: &InvalidShellArguments,
) -> (&'static RuleCode, DiagnosticWording) {
    let shell = match invalid.dialect {
        ShellDialect::Bash => "bash",
        ShellDialect::Sh => "sh",
    };
    match &invalid.problem {
        InvalidShellArgument::UnknownShortOption {
            written,
            known_letters,
        } => {
            let letters: Vec<String> = known_letters.iter().map(char::to_string).collect();
            (
                &UNKNOWN_SHELL_OPTION,
                DiagnosticWording::stating(format!("\"{written}\" is not an option of {shell}"))
                    .with_help(format!(
                        "use one of the single-letter options of {shell}: {}",
                        letters.join(", ")
                    )),
            )
        }
        InvalidShellArgument::UnknownLongOption { written, closest } => (
            &UNKNOWN_SHELL_OPTION,
            DiagnosticWording::stating(format!("\"{written}\" is not an option of {shell}"))
                .with_help(match closest {
                    Some(closest) => format!("write --{}", closest.candidate),
                    None => format!("remove it, or use a long option that {shell} --help lists"),
                }),
        ),
        InvalidShellArgument::InvalidOptionValue {
            option,
            group,
            value,
            closest,
        } => {
            let (group_name, listing_command) = match group {
                ShellOptionGroup::Set => ("set", "set -o"),
                ShellOptionGroup::Shopt => ("shopt", "shopt"),
            };
            (
                &INVALID_SHELL_OPTION_VALUE,
                DiagnosticWording::stating(format!(
                    "\"{value}\" is not a {group_name} option of {shell}"
                ))
                .with_help(match closest {
                    Some(closest) => format!("write {option} {}", closest.candidate),
                    None => format!("use a name that {listing_command} lists in {shell}"),
                }),
            )
        }
        InvalidShellArgument::MissingOptionNameListsTheOptions { option, group } => {
            let group_name = match group {
                ShellOptionGroup::Set => "set",
                ShellOptionGroup::Shopt => "shopt",
            };
            (
                &MISSING_SHELL_OPTION_VALUE,
                DiagnosticWording::stating(format!(
                    "{shell} lists its {group_name} options for \"{option}\" without an option name and exits with status 0, so the step succeeds without running the script"
                ))
                .with_help(format!("write a {group_name} option name after {option}")),
            )
        }
        InvalidShellArgument::MissingFileName { option } => (
            &SHELL_OPTION_WITHOUT_ITS_FILE_NAME,
            DiagnosticWording::stating(format!("option \"{option}\" of {shell} needs a file name"))
                .with_help(format!("write the file name after {option}")),
        ),
        InvalidShellArgument::LongOptionAfterShortOption {
            long_option,
            first_short_option,
        } => (
            &LONG_SHELL_OPTION_AFTER_SHORT_OPTION,
            DiagnosticWording::stating(format!(
                "{shell} reads \"{long_option}\" as an option only before the single-letter options"
            ))
            .with_help(format!("move {long_option} before {first_short_option}")),
        ),
    }
}

fn source_span_of_command_bytes(
    written: Option<&str>,
    selection: &Spanned<String>,
    byte_range: Range<usize>,
) -> Span {
    let command = selection.value.as_str();
    let command_start_in_source = written.and_then(|written| {
        if written == command {
            Some(0)
        } else {
            let quoted = written.len() == command.len() + 2
                && written.get(1..written.len() - 1) == Some(command);
            quoted.then_some(1)
        }
    });
    command_start_in_source
        .and_then(|command_start| {
            let start = selection.span.start().to_usize() + command_start;
            Span::new(
                ByteOffset::from_usize(start + byte_range.start)?,
                ByteOffset::from_usize(start + byte_range.end)?,
            )
        })
        .unwrap_or(selection.span)
}

fn shells_to_use_instead(available: &[&str]) -> String {
    format!(
        "use one of {} or a command with {SCRIPT_PATH_PLACEHOLDER} for the script path",
        quoted_list(available)
    )
}

fn quoted_list(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}
