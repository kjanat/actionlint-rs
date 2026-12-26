use actionlint_plugin_sdk::DiagnosticWording;
use actionlint_plugin_sdk::Reporter;
use std::ops::Range;

use actionlint_plugin_sdk::types::RunScript;
use actionlint_plugin_sdk::types::RunnerPlatform;
use actionlint_plugin_sdk::types::Severity;
use actionlint_plugin_sdk::types::ShFamilyShell;
use actionlint_plugin_sdk::types::ShellDialect;
use actionlint_plugin_sdk::types::ShellInputOtherThanTheScriptFile;
use actionlint_plugin_sdk::types::ShellOption;
use actionlint_plugin_sdk::types::ShellOptionGroup;
use actionlint_plugin_sdk::types::ShellScriptInput;
use actionlint_plugin_sdk::types::Span;
use actionlint_plugin_sdk::types::UndeterminedShellArguments;
use rshellcheck_core::Shell;

use crate::options::Options;
use crate::rshellcheck_run::RshellcheckRunSettings;
use crate::script_fixes::shellcheck_fix;
use crate::shell_script_parsing::ShellScriptFailsToParse;
use crate::startup_line::exported_names;
use crate::startup_line::startup_line;
use crate::template_variants::ReportedWhen;
use crate::template_variants::RshellcheckRunResultOverTemplateVariants;
use crate::template_variants::TemplateAssignment;
use crate::template_variants::TemplatedFinding;
use crate::template_variants::run_rshellcheck_over_template_variants;

pub(crate) fn unparsed_script_explanation(failure: &ShellScriptFailsToParse) -> String {
    failure.syntax_error.as_ref().map_or_else(
        || "cannot check a run script that ShellCheck can't read".to_owned(),
        |error| {
            format!(
                "cannot check a run script that fails to parse: {}",
                error.statement
            )
        },
    )
}

pub(crate) fn script_file_shell<'script>(
    script: &'script RunScript,
    report: &mut Reporter,
) -> Option<(ShellDialect, &'script [ShellOption])> {
    let reason = match &script.shell.sh_family {
        Some(ShFamilyShell {
            dialect,
            input: ShellScriptInput::ScriptFile(shell_command_options),
        }) => return Some((*dialect, shell_command_options)),
        Some(ShFamilyShell {
            input: ShellScriptInput::InvalidArguments,
            ..
        }) => return None,
        Some(ShFamilyShell {
            input: ShellScriptInput::OtherInput(input),
            ..
        }) => other_input_reason(*input),
        Some(ShFamilyShell {
            input: ShellScriptInput::UndeterminedArguments(arguments),
            ..
        }) => undetermined_arguments_reason(*arguments),
        None => ", a shell other than bash and sh",
    };
    report.unevaluated(
        script.step,
        format!(
            "cannot check the run scripts under shell \"{}\"{reason}",
            script.shell.command_line
        ),
    );
    None
}

/// `set -n` (`noexec`) makes the shell read commands without running them, and `set -t`
/// (`onecmd`) makes it exit after the first command.
///
/// - [Bash Reference Manual, The Set Builtin][bash-set]
///
/// [bash-set]: https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html
pub(crate) fn shell_command_options_stop_the_script_commands(
    shell_command_options: &[ShellOption],
) -> bool {
    shell_command_options.iter().any(|option| {
        option.group == ShellOptionGroup::Set
            && option.enabled
            && (option.name == "noexec" || option.name == "onecmd")
    })
}

pub(crate) fn script_span(script: &RunScript, byte_range: Range<usize>) -> Span {
    u32::try_from(byte_range.start)
        .ok()
        .zip(u32::try_from(byte_range.end).ok())
        .and_then(|(start, end)| script.document_span(start, end))
        .unwrap_or(script.span)
}

pub(crate) fn check_run_script(
    script: &RunScript,
    document_text: &str,
    options: &Options,
    report: &mut Reporter,
) {
    let Some((dialect, shell_command_options)) = script_file_shell(script, report) else {
        return;
    };
    let exported = match script.platform {
        RunnerPlatform::LinuxOrMacos => exported_names(&script.environment.names),
        RunnerPlatform::Windows | RunnerPlatform::Undetermined => Vec::new(),
    };
    let startup = startup_line(shell_command_options, &exported);
    let run_result = run_rshellcheck_over_template_variants(
        &script.text,
        &script.templates,
        &RshellcheckRunSettings {
            dialect: match dialect {
                ShellDialect::Bash => Shell::Bash,
                ShellDialect::Sh => Shell::Sh,
            },
            startup_line: startup.as_deref(),
            excluded_codes: &options.excluded_codes,
            minimum_severity: options.minimum_severity,
        },
    );
    report_rshellcheck_run_result(script, document_text, run_result, report);
}

fn report_rshellcheck_run_result(
    script: &RunScript,
    document_text: &str,
    run_result: RshellcheckRunResultOverTemplateVariants,
    report: &mut Reporter,
) {
    if let Some(failure) = &run_result.parse_failure
        && run_result.findings.is_empty()
    {
        report.unevaluated(script.step, unparsed_script_explanation(failure));
        return;
    }
    if let Some(internal_error) = run_result.dataflow_stop {
        report.unevaluated(
            script.step,
            format!(
                "cannot report dataflow findings for a run script, where ShellCheck stopped its dataflow analysis with \"{internal_error}\""
            ),
        );
    }
    for TemplatedFinding {
        finding,
        reported_when,
    } in run_result.findings
    {
        let span = script_span(script, finding.byte_range);
        let description = finding
            .description
            .strip_suffix('.')
            .unwrap_or(&finding.description);
        let fixes = finding
            .fix
            .as_deref()
            .and_then(|replacements| {
                shellcheck_fix(script, document_text, finding.code, replacements)
            })
            .into_iter()
            .collect();
        let statement = format!("{description}{}", condition_suffix(&reported_when));
        let wording = match finding.help {
            Some(help) => DiagnosticWording::stating(statement).with_help(help),
            None => DiagnosticWording::stating(statement),
        };
        report.report_family_code_with_fixes(
            &format!("SC{}", finding.code),
            severity_of(finding.severity),
            span,
            wording,
            fixes,
        );
    }
}

fn other_input_reason(input: ShellInputOtherThanTheScriptFile) -> &'static str {
    match input {
        ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString => {
            ", where the step passes the script path as the command string"
        }
        ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath => {
            ", where the shell runs the command string after -c in place of the script"
        }
        ShellInputOtherThanTheScriptFile::StandardInput => {
            ", where the shell reads its commands from standard input"
        }
        ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath => {
            ", where the shell runs the file named before {0} in place of the script"
        }
        ShellInputOtherThanTheScriptFile::NoOperand => ", whose arguments hold no {0}",
        ShellInputOtherThanTheScriptFile::HelpOrVersionOutput => {
            ", where --help or --version makes the shell exit before the script"
        }
        ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption => {
            ", where an option hands the interpreter a program in place of the script"
        }
        ShellInputOtherThanTheScriptFile::UnrecognizedInterpreter => {
            ", a shell other than bash and sh"
        }
    }
}

fn undetermined_arguments_reason(arguments: UndeterminedShellArguments) -> &'static str {
    match arguments {
        UndeterminedShellArguments::Expression => ", whose arguments hold an expression",
        UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules => {
            " outside Linux and macOS runners, where the program decides the meaning of single quotes"
        }
        UndeterminedShellArguments::OptionOutsideTheInterpreterTable => {
            ", whose options lie outside the known options of that shell"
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
    use actionlint_plugin_sdk::types::ShellCommand;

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
        use actionlint_plugin_sdk::types::CheckResult;
        use actionlint_plugin_sdk::types::EnvironmentNames;
        use actionlint_plugin_sdk::types::Report;
        use actionlint_plugin_sdk::types::Span;
        use actionlint_plugin_sdk::types::UnevaluatedSpan;

        use crate::rshellcheck_run::Finding;

        let script = RunScript {
            step: Span { start: 0, end: 12 },
            span: Span { start: 5, end: 12 },
            text: "echo $1".to_owned(),
            segments: Vec::new(),
            templates: Vec::new(),
            language: "bash".to_owned(),
            shell: ShellCommand {
                command_line: "bash".to_owned(),
                origin: actionlint_plugin_sdk::types::ShellOrigin::Step,
                interpreter: "bash".to_owned(),
                sh_family: None,
            },
            platform: RunnerPlatform::LinuxOrMacos,
            environment: EnvironmentNames {
                names: Vec::new(),
                complete: true,
            },
        };
        let mut report = Reporter::default();
        report_rshellcheck_run_result(
            &script,
            "",
            RshellcheckRunResultOverTemplateVariants {
                findings: vec![TemplatedFinding {
                    finding: Finding {
                        byte_range: 17..22,
                        severity: rshellcheck_core::Severity::WarningC,
                        code: 2154,
                        description: "Placed outside the script.".to_owned(),
                        help: None,
                        fix: None,
                    },
                    reported_when: ReportedWhen::Always,
                }],
                dataflow_stop: Some("Missing root"),
                parse_failure: None,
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
                unevaluated: vec![UnevaluatedSpan {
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
