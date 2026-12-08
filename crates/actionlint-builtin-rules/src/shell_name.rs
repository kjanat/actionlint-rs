use actionlint_diagnostic::Severity;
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
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached,
};

pub const SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER: RuleCode = RuleCode {
    name: "shell-arguments-without-script-placeholder",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached,
};

const SCRIPT_PATH_PLACEHOLDER: &str = "{0}";

// The built-in names follow _defaultArguments in upstream/actions-runner src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs:13, and the platform split follows getAvailableShellNames in upstream/actionlint internal/checking/rules/correctness/shell_validation.go.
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
        // The runner splits the shell at its first space at ScriptHandlerHelpers.cs:72 and rejects arguments without {0} at ScriptHandler.cs:245.
        let (command, arguments) = text.split_once(' ').unwrap_or((text, ""));
        let arguments = arguments.trim_start();
        if !arguments.is_empty() {
            if !arguments.contains(SCRIPT_PATH_PLACEHOLDER) {
                report.report(
                    &SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER,
                    selection.span,
                    format!(
                        "shell \"{text}\" passes arguments to \"{command}\" without {SCRIPT_PATH_PLACEHOLDER}, the placeholder for the script path"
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
            format!(
                "shell \"{text}\" is not a built-in shell{platform_clause}; use one of {} or a command with {SCRIPT_PATH_PLACEHOLDER} for the script path",
                quoted_list(available)
            ),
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
