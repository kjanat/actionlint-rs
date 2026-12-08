use actionlint_diagnostic::Severity;
use actionlint_expression_syntax::scan_template_expressions;
use actionlint_rule_api::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunStep, RunStepView,
};
use actionlint_script_analysis::{
    ScriptDiagnostics, ScriptFindingCode, ScriptFindingSeverity, ShellCheck, ShellDialect,
    ShellScript,
};
use actionlint_semantic_facts::{EffectiveShell, RunnerPlatform};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::Templated;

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

// upstream/actionlint internal/model/bundledproviders/shellcheck/preparation.jq:24 excludes these codes, and SC2153 and SC2154 whenever the environment of the script is not fully known.
const EXCLUDED_CODES: &[u32] = &[1091, 2194, 2050, 2157, 2043, 2153, 2154];

const SCRIPT_PATH_PLACEHOLDER: &str = "{0}";

impl Rule for ShellCheckScripts {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "shellcheck",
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
        let Some(dialect) = dialect_of(context.inherited().shell) else {
            return;
        };
        let masked = masked_expressions(&script.text);
        let findings = ShellCheck::excluding(EXCLUDED_CODES).diagnose(&ShellScript {
            text: &masked,
            dialect,
        });
        for finding in findings {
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
                format!("SC{number}: {description}"),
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

fn dialect_of(shell: EffectiveShell<'_>) -> Option<ShellDialect> {
    match shell {
        EffectiveShell::Selected {
            selection: Templated::Literal(selection),
            ..
        } => {
            let (command, arguments) = selection
                .value
                .split_once(' ')
                .unwrap_or((&selection.value, ""));
            let arguments = arguments.trim_start();
            if !arguments.is_empty() && !arguments.contains(SCRIPT_PATH_PLACEHOLDER) {
                return None;
            }
            match command.to_ascii_lowercase().as_str() {
                "bash" => Some(ShellDialect::Bash),
                "sh" => Some(ShellDialect::Sh),
                _ => None,
            }
        }
        // The runner runs a script without a shell through bash on Linux and macOS at upstream/actions-runner src/Runner.Worker/Handlers/ScriptHandler.cs:201.
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        } => Some(ShellDialect::Bash),
        EffectiveShell::Selected { .. }
        | EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows | RunnerPlatform::Undetermined,
        }
        | EffectiveShell::Undetermined => None,
    }
}

// upstream/actionlint internal/externallinters/preparation/mask/mask.go:17 replaces each template expression with underscores and keeps its line breaks.
fn masked_expressions(script: &str) -> String {
    let mut masked = script.as_bytes().to_vec();
    for expression in scan_template_expressions(script).terminated_expressions {
        let range = expression.delimited_span.start().to_usize()
            ..expression.delimited_span.end().to_usize();
        for byte in masked.get_mut(range).into_iter().flatten() {
            if !matches!(byte, b'\n' | b'\r') {
                *byte = b'_';
            }
        }
    }
    String::from_utf8_lossy(&masked).into_owned()
}
