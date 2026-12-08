use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunStep, RunStepView, ScopeOwner,
    StepSettings,
};
use actionlint_script_analysis::{
    ReportedWhen, ScriptFindingCode, ScriptFindingSeverity, ShellArgumentPlatform, ShellCheck,
    ShellCommandOrigin, ShellDialect, ShellInvocation, ShellScript, ShellStartup,
    TemplateAssignment, TemplatedFinding, analyze_shell_invocation,
};
use actionlint_semantic_facts::{EffectiveShell, RunnerPlatform};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{StepSequenceOwner, Templated, TemplatedMappingEntry};

pub struct ShellCheckScripts;

pub const SHELLCHECK_ERROR: RuleCode = RuleCode {
    name: "shellcheck-error",
    default_severity: Severity::Error,
};

pub const SHELLCHECK_WARNING: RuleCode = RuleCode {
    name: "shellcheck-warning",
    default_severity: Severity::Warning,
};

pub const SHELLCHECK_INFORMATION: RuleCode = RuleCode {
    name: "shellcheck-information",
    default_severity: Severity::Information,
};

pub const SHELLCHECK_STYLE: RuleCode = RuleCode {
    name: "shellcheck-style",
    default_severity: Severity::Information,
};

// upstream/actionlint internal/checking/executor/composites/script_analysis.go:132 marks the environment of every step as incompletely known because the runner process inherits further variables, so preparation.jq:24 always excludes SC2153 and SC2154.
const EXCLUDED_CODES: &[u32] = &[1091, 2194, 2050, 2157, 2043, 2153, 2154];

const RUNTIME_ENVIRONMENT_NAMES: &[&str] = &[
    "CI",
    "GITHUB_ACTION",
    "GITHUB_ACTIONS",
    "GITHUB_ACTION_REF",
    "GITHUB_ACTION_REPOSITORY",
    "GITHUB_ACTOR",
    "GITHUB_ACTOR_ID",
    "GITHUB_API_URL",
    "GITHUB_BASE_REF",
    "GITHUB_ENV",
    "GITHUB_EVENT_NAME",
    "GITHUB_EVENT_PATH",
    "GITHUB_GRAPHQL_URL",
    "GITHUB_HEAD_REF",
    "GITHUB_JOB",
    "GITHUB_OUTPUT",
    "GITHUB_PATH",
    "GITHUB_REF",
    "GITHUB_REF_NAME",
    "GITHUB_REF_PROTECTED",
    "GITHUB_REF_TYPE",
    "GITHUB_REPOSITORY",
    "GITHUB_REPOSITORY_ID",
    "GITHUB_REPOSITORY_OWNER",
    "GITHUB_REPOSITORY_OWNER_ID",
    "GITHUB_RETENTION_DAYS",
    "GITHUB_RUN_ATTEMPT",
    "GITHUB_RUN_ID",
    "GITHUB_RUN_NUMBER",
    "GITHUB_SERVER_URL",
    "GITHUB_SHA",
    "GITHUB_STATE",
    "GITHUB_STEP_SUMMARY",
    "GITHUB_TRIGGERING_ACTOR",
    "GITHUB_WORKFLOW",
    "GITHUB_WORKFLOW_REF",
    "GITHUB_WORKFLOW_SHA",
    "GITHUB_WORKSPACE",
    "RUNNER_ARCH",
    "RUNNER_DEBUG",
    "RUNNER_ENVIRONMENT",
    "RUNNER_NAME",
    "RUNNER_OS",
    "RUNNER_TEMP",
    "RUNNER_TOOL_CACHE",
];

const COMPOSITE_ONLY_RUNTIME_ENVIRONMENT_NAMES: &[&str] = &["GITHUB_ACTION_PATH"];

const BASH_COMMAND: &str = "bash";

impl Rule for ShellCheckScripts {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: crate::SHELLCHECK_RULE_ID,
        description: "Check bash and sh run scripts with ShellCheck",
        codes: &[
            &SHELLCHECK_ERROR,
            &SHELLCHECK_WARNING,
            &SHELLCHECK_INFORMATION,
            &SHELLCHECK_STYLE,
        ],
    };

    fn check<'project>(
        &self,
        subject: &RunStepView<'project>,
        context: &RuleContext<'project, RunStep>,
        report: &mut Reporter,
    ) {
        let Some(script) = &subject.run.script_text else {
            return;
        };
        let settings = context.inherited();
        let Some((dialect, startup)) = shell_invocation_of(settings) else {
            return;
        };
        let startup = startup.exporting(exported_environment_names(
            settings,
            matches!(
                context.scope().owner,
                ScopeOwner::Steps(StepSequenceOwner::CompositeAction { .. })
            ),
        ));
        let findings =
            ShellCheck::excluding(EXCLUDED_CODES).diagnose_with_templates(&ShellScript {
                text: &script.text,
                dialect,
                startup: &startup,
            });
        for TemplatedFinding {
            finding,
            reported_when,
        } in findings
        {
            let span_in_script = ByteOffset::from_usize(finding.byte_range.start)
                .zip(ByteOffset::from_usize(finding.byte_range.end))
                .and_then(|(start, end)| Span::new(start, end));
            let Some(span) = span_in_script.and_then(|span| script.source_map.source_span_of(span))
            else {
                continue;
            };
            let ScriptFindingCode::ShellCheck(number) = finding.code;
            let description = finding
                .description
                .strip_suffix('.')
                .unwrap_or(&finding.description);
            report.report(
                code_for(finding.severity),
                span,
                format!(
                    "SC{number}: {description}{}",
                    condition_suffix(&reported_when)
                ),
            );
        }
    }
}

fn code_for(severity: ScriptFindingSeverity) -> &'static RuleCode {
    match severity {
        ScriptFindingSeverity::Error => &SHELLCHECK_ERROR,
        ScriptFindingSeverity::Warning => &SHELLCHECK_WARNING,
        ScriptFindingSeverity::Information => &SHELLCHECK_INFORMATION,
        ScriptFindingSeverity::Style => &SHELLCHECK_STYLE,
    }
}

fn shell_invocation_of(settings: &StepSettings<'_>) -> Option<(ShellDialect, ShellStartup)> {
    let platform = match settings.runner.platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    };
    let invocation = match settings.shell {
        EffectiveShell::Selected {
            selection: Templated::Literal(selection),
            ..
        } => analyze_shell_invocation(&selection.value, ShellCommandOrigin::Selected, platform),
        // The runner runs a script without a shell through bash on Linux and macOS at upstream/actions-runner src/Runner.Worker/Handlers/ScriptHandler.cs:201.
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        } => analyze_shell_invocation(BASH_COMMAND, ShellCommandOrigin::RunnerDefault, platform),
        EffectiveShell::Selected { .. }
        | EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows | RunnerPlatform::Undetermined,
        }
        | EffectiveShell::Undetermined => return None,
    };
    match invocation {
        ShellInvocation::ReadsRunBlockAsScriptFile { dialect, startup } => Some((dialect, startup)),
        ShellInvocation::Unsupported(_) => None,
    }
}

// Only Linux and macOS runners keep the spelling of every name, as EnvironmentAlternatives in upstream/actionlint internal/model/scripts/environment.go:140 marks the case of Windows names unknown.
fn exported_environment_names(settings: &StepSettings<'_>, composite: bool) -> Vec<String> {
    if settings.runner.platform != RunnerPlatform::MacOsOrLinux {
        return Vec::new();
    }
    let declared = settings
        .environment
        .blocks()
        .iter()
        .filter_map(|block| match block {
            Templated::Literal(mapping) => Some(&mapping.value.entries),
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        })
        .flatten()
        .filter_map(|entry| match entry {
            TemplatedMappingEntry::Named { name, .. } => Some(name.value.as_str()),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        });
    let runtime = RUNTIME_ENVIRONMENT_NAMES.iter().copied().chain(
        COMPOSITE_ONLY_RUNTIME_ENVIRONMENT_NAMES
            .iter()
            .copied()
            .filter(|_| composite),
    );
    declared.chain(runtime).map(str::to_owned).collect()
}

fn condition_suffix(reported_when: &ReportedWhen) -> String {
    let ReportedWhen::SomeVariants { alternatives } = reported_when else {
        return String::new();
    };
    if alternatives.is_empty() {
        return String::new();
    }
    let alternatives: Vec<String> = alternatives
        .iter()
        .map(|assignments| {
            assignments
                .iter()
                .map(|TemplateAssignment { template, value }| {
                    format!("{template} is {}", quoted(value))
                })
                .collect::<Vec<_>>()
                .join(" and ")
        })
        .collect();
    format!(" (when {})", alternatives.join(" or "))
}

fn quoted(value: &str) -> String {
    let mut quoted = String::from('"');
    for character in value.chars() {
        match character {
            '"' | '\\' => {
                quoted.push('\\');
                quoted.push(character);
            }
            other if is_invisible_or_unusual(other) => {
                quoted.push_str(&format!("U+{:04X}", u32::from(other)));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

fn is_invisible_or_unusual(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
        )
}
