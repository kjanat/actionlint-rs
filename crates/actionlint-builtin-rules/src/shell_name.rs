use crate::pinned_sources;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, ShellSelection,
    ShellSelectionView,
};
use actionlint_semantic_facts::RunnerPlatform;
use actionlint_workflow_model::Templated;

pub struct ShellName;

pub const UNKNOWN_SHELL_NAME: RuleCode = RuleCode {
    name: "unknown-shell-name",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/Handlers/ScriptHandler.cs", 245),
    ),
};

pub const SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER: RuleCode = RuleCode {
    name: "shell-arguments-without-script-placeholder",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/Handlers/ScriptHandler.cs", 245),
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
        ],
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
        report.report(
            &UNKNOWN_SHELL_NAME,
            selection.span,
            DiagnosticWording::stating(format!(
                "shell \"{text}\" is not a built-in shell{platform_clause}"
            ))
            .with_help(format!(
                "use one of {} or a command with {SCRIPT_PATH_PLACEHOLDER} for the script path",
                quoted_list(available)
            )),
        );
    }
}

fn shells_on(platform: RunnerPlatform) -> &'static [&'static str] {
    match platform {
        RunnerPlatform::MacOsOrLinux => SHELLS_ON_MAC_OS_OR_LINUX,
        RunnerPlatform::Windows => SHELLS_ON_WINDOWS,
        RunnerPlatform::Undetermined => SHELLS_ON_ANY_PLATFORM,
    }
}

fn quoted_list(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}
