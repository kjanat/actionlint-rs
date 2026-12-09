use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunStep, RunStepView,
    ScopeOwner, StepSettings,
};
use actionlint_script_analysis::{
    ReportedWhen, ScriptDiagnosisCompleteness, ScriptFindingCode, ScriptFindingSeverity,
    ShellCheck, ShellScript, TemplateAssignment, TemplatedDiagnosis, TemplatedFinding,
    UndeterminedShellArguments, UnsupportedShellInvocation,
};
use actionlint_semantic_facts::{RunnerPlatform, UndeterminedShell};
use actionlint_workflow_model::{StepSequenceOwner, Templated, TemplatedMappingEntry};

use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::script_shell::{ScriptShell, UncheckedScriptShell, shell_invocation_of};

pub trait RunScriptDiagnostics {
    fn diagnose_run_script(&self, script: &ShellScript<'_>) -> TemplatedDiagnosis;
}

impl RunScriptDiagnostics for ShellCheck {
    fn diagnose_run_script(&self, script: &ShellScript<'_>) -> TemplatedDiagnosis {
        self.diagnose_with_templates(script)
    }
}

pub struct ShellCheckScripts<Backend: RunScriptDiagnostics = ShellCheck> {
    backend: Backend,
}

impl ShellCheckScripts {
    pub fn new() -> Self {
        Self::with_backend(ShellCheck::excluding(EXCLUDED_CODES))
    }
}

impl Default for ShellCheckScripts {
    fn default() -> Self {
        Self::new()
    }
}

impl<Backend: RunScriptDiagnostics> ShellCheckScripts<Backend> {
    pub fn with_backend(backend: Backend) -> Self {
        Self { backend }
    }
}

pub const SHELLCHECK_ERROR: RuleCode = RuleCode {
    name: "shellcheck-error",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const SHELLCHECK_WARNING: RuleCode = RuleCode {
    name: "shellcheck-warning",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const SHELLCHECK_INFORMATION: RuleCode = RuleCode {
    name: "shellcheck-information",
    default_severity: Severity::Information,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const SHELLCHECK_STYLE: RuleCode = RuleCode {
    name: "shellcheck-style",
    default_severity: Severity::Information,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

/// actionlint marks the environment of every step as incompletely known because the runner process
/// inherits further variables, so its ShellCheck preparation always excludes SC2153 and SC2154.
///
/// - the unknown names: [`script_analysis.go`, line 132][unknown-names]
/// - the excluded codes: [`preparation.jq`, line 25][excluded-codes]
///
/// [unknown-names]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/executor/composites/script_analysis.go#L132
/// [excluded-codes]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/bundledproviders/shellcheck/preparation.jq#L25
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

impl<Backend: RunScriptDiagnostics + 'static> Rule for ShellCheckScripts<Backend> {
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
        let (dialect, startup) = match shell_invocation_of(settings) {
            ScriptShell::ReadsRunBlockAsScriptFile { dialect, startup } => (dialect, startup),
            ScriptShell::StopsBeforeTheScript
            | ScriptShell::Unchecked(UncheckedScriptShell::Undetermined(
                UndeterminedShell::CompositeStepWithoutShell,
            )) => return,
            ScriptShell::Unchecked(unchecked) => {
                report.report_skipped_analysis(
                    subject.step.span,
                    skipped_script_explanation(&unchecked),
                );
                return;
            }
        };
        let startup = startup.exporting(exported_environment_names(
            settings,
            matches!(
                context.scope().owner,
                ScopeOwner::Steps(StepSequenceOwner::CompositeAction { .. })
            ),
        ));
        let diagnosis = self.backend.diagnose_run_script(&ShellScript {
            text: &script.text,
            dialect,
            startup: &startup,
        });
        match diagnosis.completeness {
            ScriptDiagnosisCompleteness::Complete => {}
            ScriptDiagnosisCompleteness::DataflowChecksStopped { internal_error } => {
                report.report_skipped_analysis(
                    subject.step.span,
                    dataflow_stop_explanation(internal_error),
                );
            }
        }
        for TemplatedFinding {
            finding,
            reported_when,
        } in diagnosis.findings
        {
            let span = source_span_of_run_script_bytes(
                subject.step,
                subject.run,
                script,
                finding.byte_range,
            );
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

fn dataflow_stop_explanation(internal_error: &str) -> String {
    format!(
        "rule {} reports no dataflow findings for a run script, where ShellCheck stopped its dataflow analysis with \"{internal_error}\"",
        crate::SHELLCHECK_RULE_ID
    )
}

fn skipped_script_explanation(unchecked: &UncheckedScriptShell) -> String {
    let rule = crate::SHELLCHECK_RULE_ID;
    match unchecked {
        UncheckedScriptShell::UnsupportedInvocation { command, reason } => match reason {
            UnsupportedShellInvocation::UnrecognizedInterpreter => format!(
                "rule {rule} checks only bash and sh, and skips the run scripts under shell \"{command}\""
            ),
            UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile => format!(
                "rule {rule} skips the run scripts under shell \"{command}\", where the shell reads no script file from {{0}}"
            ),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::TemplateExpression,
            ) => format!(
                "rule {rule} skips the run scripts under shell \"{command}\", whose arguments hold an expression"
            ),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules,
            ) => format!(
                "rule {rule} skips the run scripts under shell \"{command}\" outside Linux and macOS runners, where the program decides the meaning of single quotes"
            ),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::OptionOutsideTheInterpreterTable,
            ) => format!(
                "rule {rule} skips the run scripts under shell \"{command}\", whose options lie outside the options it knows for that shell"
            ),
        },
        UncheckedScriptShell::SelectedByExpression => {
            format!("rule {rule} skips the run scripts whose shell holds an expression")
        }
        UncheckedScriptShell::RunnerDefaultOnWindows => format!(
            "rule {rule} skips the run scripts without a shell on Windows runners, which run them in PowerShell"
        ),
        UncheckedScriptShell::RunnerDefaultOnUndeterminedPlatform => format!(
            "rule {rule} skips the run scripts without a shell on runners of unknown platform"
        ),
        UncheckedScriptShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression) => {
            format!("rule {rule} skips the run scripts under run defaults written as an expression")
        }
        UncheckedScriptShell::Undetermined(UndeterminedShell::JobContainerUndetermined) => format!(
            "rule {rule} skips the run scripts without a shell in a job whose container image is an expression or missing"
        ),
        UncheckedScriptShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell) => {
            format!("rule {rule} skips the run scripts without a shell in a composite action")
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

/// Only Linux and macOS runners keep the spelling of every name, as `EnvironmentAlternatives`
/// marks the case of Windows names unknown.
///
/// - Windows names merge without case: [`environment.go`, lines 160 to 161][windows-merge]
/// - the case flag: [`environment.go`, line 182][case-known]
///
/// [windows-merge]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/scripts/environment.go#L160-L161
/// [case-known]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/scripts/environment.go#L182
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
