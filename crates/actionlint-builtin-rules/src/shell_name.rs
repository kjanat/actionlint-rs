use std::ops::Range;

use crate::script_shell::shell_argument_platform;
use crate::source_text_edits::{
    close_spelling_rename, report_with_fix_when_available, verbatim_scalar_replacement,
};
use crate::{github_probe_runs, pinned_sources};
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, ProposedFix, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence, ShellSelection, ShellSelectionView,
};
use actionlint_script_analysis::{
    InvalidShellArgument, InvalidShellArguments, ShellCommandOrigin, ShellDialect, ShellInvocation,
    ShellOptionGroup, analyze_shell_invocation,
};
use actionlint_semantic_facts::RunnerPlatform;
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{Spanned, Templated};

pub struct ShellName;

pub const UNKNOWN_SHELL_NAME: RuleCode = RuleCode {
    name: "unknown-shell-name",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/Handlers/ScriptHandler.cs", 245),
    ),
};

pub const SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER: RuleCode = RuleCode {
    name: "shell-arguments-without-script-placeholder",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/Handlers/ScriptHandler.cs", 245),
    ),
};

pub const UNKNOWN_SHELL_OPTION: RuleCode = RuleCode {
    name: "unknown-shell-option",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::BASH_UNKNOWN_LONG_OPTION_PROBE,
                github_probe_runs::BASH_UNKNOWN_SHORT_OPTION_PROBE,
            ],
        },
    ),
};

pub const INVALID_SHELL_OPTION_VALUE: RuleCode = RuleCode {
    name: "invalid-shell-option-value",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::BASH_SET_OPTION_VALUE_WITH_DASH_PROBE,
                github_probe_runs::BASH_SET_OPTION_VALUE_WITH_DASH_IN_DEFAULTS_PROBE,
                github_probe_runs::BASH_UNKNOWN_SHOPT_OPTION_PROBE,
                github_probe_runs::BASH_SCRIPT_PATH_AS_SET_OPTION_VALUE_PROBE,
            ],
        },
    ),
};

pub const MISSING_SHELL_OPTION_VALUE: RuleCode = RuleCode {
    name: "missing-shell-option-value",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::BASH_SET_OPTION_AFTER_THE_SCRIPT_PATH_PROBE],
        },
    ),
};

pub const SHELL_OPTION_WITHOUT_ITS_FILE_NAME: RuleCode = RuleCode {
    name: "shell-option-without-its-file-name",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::go_implementation_line("internal/model/commands/invocation.go", 368),
    ),
};

pub const LONG_SHELL_OPTION_AFTER_SHORT_OPTION: RuleCode = RuleCode {
    name: "long-shell-option-after-short-option",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::BASH_LONG_OPTION_AFTER_SHORT_OPTION_PROBE],
        },
    ),
};

const SCRIPT_PATH_PLACEHOLDER: &str = "{0}";

/// The built-in names follow `_defaultArguments` in the runner, and the platform split follows
/// `getAvailableShellNames` in actionlint.
///
/// - `_defaultArguments`: [`ScriptHandlerHelpers.cs`, line 13][default-arguments]
/// - `getAvailableShellNames`: [`shell_validation.go`, line 75][available-shell-names]
///
/// [default-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L13
/// [available-shell-names]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/shell_validation.go#L75
const SHELLS_ON_ANY_PLATFORM: &[&str] = &["bash", "cmd", "powershell", "pwsh", "python", "sh"];
const SHELLS_ON_WINDOWS: &[&str] = &["bash", "cmd", "powershell", "pwsh", "python"];
const SHELLS_ON_MAC_OS_OR_LINUX: &[&str] = &["bash", "pwsh", "python", "sh"];

impl Rule for ShellName {
    type Subject = ShellSelection;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "shell-name",
        description: "Validate shells chosen for run steps against the runner's built-in shells",
        codes: &[
            &UNKNOWN_SHELL_NAME,
            &SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER,
            &UNKNOWN_SHELL_OPTION,
            &INVALID_SHELL_OPTION_VALUE,
            &MISSING_SHELL_OPTION_VALUE,
            &SHELL_OPTION_WITHOUT_ITS_FILE_NAME,
            &LONG_SHELL_OPTION_AFTER_SHORT_OPTION,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ShellSelectionView<'project>,
        context: &RuleContext<'project, ShellSelection>,
        report: &mut Reporter,
    ) {
        let Templated::Literal(selection) = subject.selection else {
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
            let platform = shell_argument_platform(context.inherited().platform);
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
        let platform = context.inherited().platform;
        let available = shells_on(platform);
        let name = command.to_ascii_lowercase();
        if available.contains(&name.as_str()) {
            return;
        }
        let platform_clause = match platform {
            RunnerPlatform::MacOsOrLinux => " on macOS or Linux",
            RunnerPlatform::Windows => " on Windows",
            RunnerPlatform::Undetermined => "",
        };
        let fix = close_spelling_rename(context, selection.span, text, available.iter().copied());
        report_with_fix_when_available(
            report,
            &UNKNOWN_SHELL_NAME,
            selection.span,
            DiagnosticWording::stating(format!(
                "shell \"{text}\" is not a built-in shell{platform_clause}"
            ))
            .with_help(format!(
                "use one of {} or a command with {SCRIPT_PATH_PLACEHOLDER} for the script path",
                quoted_list(available)
            )),
            fix,
        );
    }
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
        RunnerPlatform::Windows => SHELLS_ON_WINDOWS,
        RunnerPlatform::Undetermined => SHELLS_ON_ANY_PLATFORM,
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

fn quoted_list(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}
