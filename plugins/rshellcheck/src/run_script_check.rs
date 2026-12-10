use actionlint_plugin_sdk::Reporter;
use actionlint_plugin_sdk::types::{
    EffectiveShell, RunScript, RunnerPlatform, Severity, ShFamilyShell, ShellCommand, ShellDialect,
    ShellScriptInput, UndeterminedShell, UndeterminedShellArguments,
};
use rshellcheck_core::Shell;

use crate::options::Options;
use crate::shellcheck_diagnosis::ShellCheckRun;
use crate::startup_line::{exported_names, startup_line};
use crate::template_variants::{
    ReportedWhen, TemplateAssignment, TemplatedDiagnosis, TemplatedFinding, diagnose_with_templates,
};

pub(crate) fn check_run_script(script: &RunScript, options: &Options, report: &mut Reporter) {
    let (dialect, shell_options) = match &script.shell {
        EffectiveShell::Command(ShellCommand {
            sh_family:
                Some(ShFamilyShell {
                    dialect,
                    input: ShellScriptInput::ScriptFile(shell_options),
                }),
            ..
        }) => (dialect, shell_options),
        EffectiveShell::Command(ShellCommand {
            sh_family:
                Some(ShFamilyShell {
                    input: ShellScriptInput::InvalidArguments,
                    ..
                }),
            ..
        })
        | EffectiveShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell) => return,
        EffectiveShell::Command(command) => {
            report.skip(script.step, unchecked_command_explanation(command));
            return;
        }
        EffectiveShell::Undetermined(reason) => {
            report.skip(script.step, undetermined_shell_explanation(*reason));
            return;
        }
    };
    let exported = match script.platform {
        RunnerPlatform::LinuxOrMacos => exported_names(&script.environment.names),
        RunnerPlatform::Windows | RunnerPlatform::Undetermined => Vec::new(),
    };
    let startup = startup_line(shell_options, &exported);
    let diagnosis = diagnose_with_templates(
        &script.text,
        &script.templates,
        &ShellCheckRun {
            dialect: match dialect {
                ShellDialect::Bash => Shell::Bash,
                ShellDialect::Sh => Shell::Sh,
            },
            startup_line: startup.as_deref(),
            excluded_codes: &options.excluded_codes,
            minimum_severity: options.minimum_severity,
        },
    );
    report_diagnosis(script, diagnosis, report);
}

fn report_diagnosis(script: &RunScript, diagnosis: TemplatedDiagnosis, report: &mut Reporter) {
    if let Some(internal_error) = diagnosis.dataflow_stop {
        report.skip(
            script.step,
            format!(
                "cannot report dataflow findings for a run script, where ShellCheck stopped its dataflow analysis with \"{internal_error}\""
            ),
        );
    }
    for TemplatedFinding {
        finding,
        reported_when,
    } in diagnosis.findings
    {
        let span = u32::try_from(finding.byte_range.start)
            .ok()
            .zip(u32::try_from(finding.byte_range.end).ok())
            .and_then(|(start, end)| script.document_span(start, end))
            .unwrap_or(script.span);
        let description = finding
            .description
            .strip_suffix('.')
            .unwrap_or(&finding.description);
        report.report_family_code(
            &format!("SC{}", finding.code),
            severity_of(finding.severity),
            span,
            format!("{description}{}", condition_suffix(&reported_when)),
        );
    }
}

fn unchecked_command_explanation(command: &ShellCommand) -> String {
    let shell = &command.command_line;
    match &command.sh_family {
        None => format!(
            "cannot check the run scripts under shell \"{shell}\", a shell other than bash and sh"
        ),
        Some(ShFamilyShell {
            input: ShellScriptInput::UndeterminedArguments(reason),
            ..
        }) => match reason {
            UndeterminedShellArguments::Expression => format!(
                "cannot check the run scripts under shell \"{shell}\", whose arguments hold an expression"
            ),
            UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules => format!(
                "cannot check the run scripts under shell \"{shell}\" outside Linux and macOS runners, where the program decides the meaning of single quotes"
            ),
            UndeterminedShellArguments::OptionOutsideTheInterpreterTable => format!(
                "cannot check the run scripts under shell \"{shell}\", whose options lie outside the known options of that shell"
            ),
        },
        Some(ShFamilyShell {
            input:
                ShellScriptInput::OtherInput
                | ShellScriptInput::InvalidArguments
                | ShellScriptInput::ScriptFile(_),
            ..
        }) => format!(
            "cannot check the run scripts under shell \"{shell}\", where the shell reads no script file from {{0}}"
        ),
    }
}

fn undetermined_shell_explanation(reason: UndeterminedShell) -> &'static str {
    match reason {
        UndeterminedShell::WrittenAsExpression => {
            "cannot check the run scripts whose shell holds an expression"
        }
        UndeterminedShell::RunnerDefaultOnWindows => {
            "cannot check the run scripts without a shell on Windows runners, which run them in PowerShell"
        }
        UndeterminedShell::RunnerDefaultOnUndeterminedPlatform => {
            "cannot check the run scripts without a shell on runners of unknown platform"
        }
        UndeterminedShell::RunDefaultsWrittenAsExpression => {
            "cannot check the run scripts under run defaults written as an expression"
        }
        UndeterminedShell::JobContainerUndetermined => {
            "cannot check the run scripts without a shell in a job whose container image is an expression or missing"
        }
        UndeterminedShell::CompositeStepWithoutShell => {
            "cannot check the run scripts without a shell in a composite action"
        }
    }
}

fn severity_of(severity: rshellcheck_core::Severity) -> Severity {
    match severity {
        rshellcheck_core::Severity::ErrorC => Severity::Error,
        rshellcheck_core::Severity::WarningC => Severity::Warning,
        rshellcheck_core::Severity::InfoC | rshellcheck_core::Severity::StyleC => {
            Severity::Information
        }
    }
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
                    format!(
                        "{} is {}",
                        with_unusual_characters_named(template),
                        quoted(value)
                    )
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

fn with_unusual_characters_named(text: &str) -> String {
    text.chars()
        .map(|character| {
            if is_invisible_or_unusual(character) {
                format!("U+{:04X}", u32::from(character))
            } else {
                character.to_string()
            }
        })
        .collect()
}

fn is_invisible_or_unusual(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_condition_names_each_template_and_value_with_invisible_characters_as_code_points() {
        let reported_when = ReportedWhen::SomeVariants {
            alternatives: vec![
                vec![TemplateAssignment {
                    template: "${{ inputs.a\u{200B} }}".to_owned(),
                    value: "say \"hi\"\u{FEFF}".to_owned(),
                }],
                vec![
                    TemplateAssignment {
                        template: "${{ inputs.b }}".to_owned(),
                        value: "\\".to_owned(),
                    },
                    TemplateAssignment {
                        template: "${{ inputs.c }}".to_owned(),
                        value: "\t".to_owned(),
                    },
                ],
            ],
        };
        similar_asserts::assert_eq!(
            actual: condition_suffix(&reported_when),
            expected: r#" (when ${{ inputs.aU+200B }} is "say \"hi\"U+FEFF" or ${{ inputs.b }} is "\\" and ${{ inputs.c }} is "U+0009")"#
        );
        similar_asserts::assert_eq!(actual: condition_suffix(&ReportedWhen::Always), expected: "");
        similar_asserts::assert_eq!(
            actual: condition_suffix(&ReportedWhen::SomeVariants {
                alternatives: Vec::new()
            }),
            expected: ""
        );
    }

    #[test]
    fn a_stopped_dataflow_analysis_is_skipped_and_an_unplaced_finding_lands_on_the_script() {
        use actionlint_plugin_sdk::types::{
            CheckResult, EnvironmentNames, Report, SkippedAnalysis, Span,
        };

        use crate::shellcheck_diagnosis::Finding;

        let script = RunScript {
            step: Span { start: 0, end: 12 },
            span: Span { start: 5, end: 12 },
            text: "echo $1".to_owned(),
            segments: Vec::new(),
            templates: Vec::new(),
            shell: EffectiveShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell),
            platform: RunnerPlatform::LinuxOrMacos,
            environment: EnvironmentNames {
                names: Vec::new(),
                complete: true,
            },
        };
        let mut report = Reporter::default();
        report_diagnosis(
            &script,
            TemplatedDiagnosis {
                findings: vec![TemplatedFinding {
                    finding: Finding {
                        byte_range: 17..22,
                        severity: rshellcheck_core::Severity::WarningC,
                        code: 2154,
                        description: "Placed outside the script.".to_owned(),
                    },
                    reported_when: ReportedWhen::Always,
                }],
                dataflow_stop: Some("Missing root"),
            },
            &mut report,
        );
        similar_asserts::assert_eq!(
            actual: report.into_result(None),
            expected: CheckResult {
                reports: vec![Report {
                    code: "SC2154".to_owned(),
                    severity: Some(Severity::Warning),
                    origin: Span { start: 5, end: 12 },
                    reported_through: Vec::new(),
                    message: "Placed outside the script".to_owned(),
                    help: None,
                    fixes: Vec::new(),
                }],
                skipped: vec![SkippedAnalysis {
                    span: Span { start: 0, end: 12 },
                    explanation: "cannot report dataflow findings for a run script, where ShellCheck stopped its dataflow analysis with \"Missing root\"".to_owned(),
                }],
                failure: None,
            }
        );
    }

    #[test]
    fn shellcheck_severities_map_to_the_three_severities_of_a_report() {
        similar_asserts::assert_eq!(
            actual: [
                rshellcheck_core::Severity::ErrorC,
                rshellcheck_core::Severity::WarningC,
                rshellcheck_core::Severity::InfoC,
                rshellcheck_core::Severity::StyleC,
            ]
            .map(severity_of),
            expected: [
                Severity::Error,
                Severity::Warning,
                Severity::Information,
                Severity::Information,
            ]
        );
    }
}
