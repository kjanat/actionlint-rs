mod errexit_status;
mod exit_status_parameter_reads_under_errexit;
mod options;
mod rshellcheck_run;
mod run_script_check;
mod script_fixes;
mod shell_script_parsing;
mod shell_syntax_error;
mod startup_line;
mod template_variants;

use actionlint_plugin_sdk::CheckInput;
use actionlint_plugin_sdk::Plugin;
use actionlint_plugin_sdk::PluginRules;
use actionlint_plugin_sdk::Reporter;
use actionlint_plugin_sdk::Rule;
use actionlint_plugin_sdk::RuleCodeFamily;
use actionlint_plugin_sdk::RuleMetadata;
use actionlint_plugin_sdk::types::RunScript;

use crate::errexit_status::ErrexitStatus;
use crate::options::parse_options;
use crate::run_script_check::check_run_script;

const PLUGIN_NAME: &str = "rshellcheck";

const SHELLCHECK_CODES: RuleCodeFamily = RuleCodeFamily { prefix: "SC" };

struct ShellCheckRunScripts;

impl Rule for ShellCheckRunScripts {
    type Subject = actionlint_plugin_sdk::RunScript;

    const METADATA: RuleMetadata = RuleMetadata::new(
        PLUGIN_NAME,
        "Check bash and sh run scripts with ShellCheck",
        &[],
    )
    .with_code_families(&[&SHELLCHECK_CODES])
    .reading_script_languages(&["bash", "sh"]);

    fn check(
        &self,
        script: &RunScript,
        input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        let options = parse_options(input.options)?;
        check_run_script(script, &input.document.text, &options, report);
        Ok(())
    }
}

struct RshellcheckPlugin;

impl Plugin for RshellcheckPlugin {
    const NAME: &'static str = PLUGIN_NAME;

    fn rules() -> PluginRules {
        PluginRules::new()
            .with_rule(ShellCheckRunScripts)
            .with_rule(ErrexitStatus)
    }
}

actionlint_plugin_sdk::export_plugin!(RshellcheckPlugin);

#[cfg(test)]
mod tests {
    use actionlint_plugin_sdk::check_plugin_rule;
    use actionlint_plugin_sdk::types::CheckResult;
    use actionlint_plugin_sdk::types::Document;
    use actionlint_plugin_sdk::types::DocumentKind;
    use actionlint_plugin_sdk::types::EnvironmentNames;
    use actionlint_plugin_sdk::types::FixApplicability;
    use actionlint_plugin_sdk::types::Occurrence;
    use actionlint_plugin_sdk::types::Report;
    use actionlint_plugin_sdk::types::RunnerPlatform;
    use actionlint_plugin_sdk::types::Severity;
    use actionlint_plugin_sdk::types::ShFamilyShell;
    use actionlint_plugin_sdk::types::ShellCommand;
    use actionlint_plugin_sdk::types::ShellDialect;
    use actionlint_plugin_sdk::types::ShellInputOtherThanTheScriptFile;
    use actionlint_plugin_sdk::types::ShellOption;
    use actionlint_plugin_sdk::types::ShellOptionGroup;
    use actionlint_plugin_sdk::types::ShellOrigin;
    use actionlint_plugin_sdk::types::ShellScriptInput;
    use actionlint_plugin_sdk::types::SourceSegment;
    use actionlint_plugin_sdk::types::SourceSegmentKind;
    use actionlint_plugin_sdk::types::Span;
    use actionlint_plugin_sdk::types::TextRange;
    use actionlint_plugin_sdk::types::UndeterminedShellArguments;
    use actionlint_plugin_sdk::types::UnevaluatedSpan;

    use super::*;

    const STEP: Span = Span { start: 0, end: 30 };

    fn bash(input: ShellScriptInput) -> ShellCommand {
        ShellCommand {
            command_line: "bash".to_owned(),
            origin: ShellOrigin::RunnerDefault,
            interpreter: "bash".to_owned(),
            sh_family: Some(ShFamilyShell {
                dialect: ShellDialect::Bash,
                input,
            }),
        }
    }

    fn script(text: &str, shell: ShellCommand, platform: RunnerPlatform) -> RunScript {
        let length = u32::try_from(text.len()).unwrap();
        RunScript {
            step: STEP,
            span: Span {
                start: 10,
                end: 10 + length,
            },
            text: text.to_owned(),
            segments: vec![SourceSegment {
                text: TextRange {
                    start: 0,
                    end: length,
                },
                document: Span {
                    start: 10,
                    end: 10 + length,
                },
                kind: SourceSegmentKind::Copied,
            }],
            templates: Vec::new(),
            language: "bash".to_owned(),
            shell,
            platform,
            environment: EnvironmentNames {
                names: vec!["foo".to_owned()],
                complete: true,
            },
        }
    }

    fn check(options: &str, script: RunScript) -> CheckResult {
        check_plugin_rule::<RshellcheckPlugin>(
            PLUGIN_NAME,
            &CheckInput {
                document: &Document {
                    path: ".github/workflows/ci.yml".to_owned(),
                    kind: DocumentKind::Workflow,
                    text: String::new(),
                },
                options,
            },
            &[Occurrence::RunScript(script)],
        )
    }

    fn codes(result: &CheckResult) -> Vec<&str> {
        result
            .reports
            .iter()
            .map(|report| report.code.as_str())
            .collect()
    }

    fn script_file() -> ShellScriptInput {
        ShellScriptInput::ScriptFile(Vec::new())
    }

    #[test]
    fn a_finding_reports_its_shellcheck_code_and_severity_at_the_document_span() {
        similar_asserts::assert_eq!(
            actual: check(
                "{}",
                script("echo $1", bash(script_file()), RunnerPlatform::LinuxOrMacos)
            ),
            expected: CheckResult {
                reports: vec![Report {
                    code: "SC2086".to_owned(),
                    severity: Some(Severity::Information),
                    origin: Span { start: 15, end: 17 },
                    reported_through: Vec::new(),
                    message: "Double quote to prevent globbing and word splitting".to_owned(),
                    help: None,
                    fixes: Vec::new(),
                }],
                unevaluated: Vec::new(),
                failure: None,
            }
        );
    }

    #[test]
    fn a_syntax_error_is_the_only_finding_of_its_script_and_an_excluded_one_leaves_it_unevaluated()
    {
        let broken = |options| {
            check(
                options,
                script(
                    "echo $1; echo don't",
                    bash(script_file()),
                    RunnerPlatform::LinuxOrMacos,
                ),
            )
        };
        similar_asserts::assert_eq!(
            actual: broken("{}"),
            expected: CheckResult {
                reports: vec![Report {
                    code: "SC1073".to_owned(),
                    severity: Some(Severity::Error),
                    origin: Span { start: 27, end: 28 },
                    reported_through: Vec::new(),
                    message: "this single quote is never closed, bash stops here".to_owned(),
                    help: Some("put the text in double quotes to write an apostrophe".to_owned()),
                    fixes: Vec::new(),
                }],
                unevaluated: Vec::new(),
                failure: None,
            }
        );
        let excluded = broken(r#"{"exclude": ["SC1073"]}"#);
        similar_asserts::assert_eq!(
            actual: (codes(&excluded), excluded.unevaluated.clone()),
            expected: (Vec::<&str>::new(), vec![UnevaluatedSpan {
                span: STEP,
                explanation: "cannot check a run script that fails to parse: this single quote is never closed, bash stops here".to_owned(),
            }])
        );
    }

    fn fixed_documents(
        document_text: &str,
        script_text: &str,
    ) -> Vec<(String, String, FixApplicability, String)> {
        let value_start =
            u32::try_from(document_text.find("run: ").unwrap() + "run: ".len()).unwrap();
        let script_start = u32::try_from(document_text.find(script_text).unwrap()).unwrap();
        let length = u32::try_from(script_text.len()).unwrap();
        let mut script = script(
            script_text,
            bash(script_file()),
            RunnerPlatform::LinuxOrMacos,
        );
        script.span = Span {
            start: value_start,
            end: u32::try_from(document_text.trim_end().len()).unwrap(),
        };
        script.segments[0].document = Span {
            start: script_start,
            end: script_start + length,
        };
        let result = check_plugin_rule::<RshellcheckPlugin>(
            PLUGIN_NAME,
            &CheckInput {
                document: &Document {
                    path: ".github/workflows/ci.yml".to_owned(),
                    kind: DocumentKind::Workflow,
                    text: document_text.to_owned(),
                },
                options: "{}",
            },
            &[Occurrence::RunScript(script)],
        );
        result
            .reports
            .into_iter()
            .flat_map(|report| {
                report.fixes.into_iter().map(move |fix| {
                    let mut fixed = document_text.to_owned();
                    for edit in fix.edits.iter().rev() {
                        fixed.replace_range(
                            usize::try_from(edit.span.start).unwrap()
                                ..usize::try_from(edit.span.end).unwrap(),
                            &edit.replacement,
                        );
                    }
                    (report.code.clone(), fix.title, fix.applicability, fixed)
                })
            })
            .collect()
    }

    #[test]
    fn a_shellcheck_fix_becomes_a_fix_written_for_the_scalar_style_of_the_run_value() {
        let fix = |fixed: &str| {
            vec![(
                "SC2086".to_owned(),
                "Apply the ShellCheck fix of SC2086".to_owned(),
                FixApplicability::NeedsReview,
                fixed.to_owned(),
            )]
        };
        similar_asserts::assert_eq!(
            actual: fixed_documents("- run: echo $file\n", "echo $file"),
            expected: fix("- run: echo \"$file\"\n")
        );
        similar_asserts::assert_eq!(
            actual: fixed_documents("- run: \"echo $file\"\n", "echo $file"),
            expected: fix("- run: \"echo \\\"$file\\\"\"\n")
        );
        similar_asserts::assert_eq!(
            actual: fixed_documents("- run: 'echo $file'\n", "echo $file"),
            expected: fix("- run: 'echo \"$file\"'\n")
        );
    }

    #[test]
    fn the_environment_names_are_exported_on_linux_and_macos_only() {
        let assignment = |platform| check("{}", script("foo=1", bash(script_file()), platform));
        similar_asserts::assert_eq!(
            actual: [
                codes(&assignment(RunnerPlatform::LinuxOrMacos)),
                codes(&assignment(RunnerPlatform::Windows)),
                codes(&assignment(RunnerPlatform::Undetermined)),
            ],
            expected: [vec![], vec!["SC2034"], vec!["SC2034"]]
        );
    }

    #[test]
    fn the_shell_options_of_the_shell_command_reach_rshellcheck() {
        let errexit = ShellScriptInput::ScriptFile(vec![ShellOption {
            group: ShellOptionGroup::Set,
            name: "errexit".to_owned(),
            enabled: true,
        }]);
        let change_directory = |input| {
            check(
                "{}",
                script("cd build", bash(input), RunnerPlatform::LinuxOrMacos),
            )
        };
        similar_asserts::assert_eq!(
            actual: [
                codes(&change_directory(script_file())),
                codes(&change_directory(errexit))
            ],
            expected: [vec!["SC2164"], vec![]]
        );
    }

    #[test]
    fn a_script_that_rshellcheck_cannot_check_is_unevaluated_with_the_reason() {
        let command = |command_line: &str, sh_family| ShellCommand {
            command_line: command_line.to_owned(),
            origin: ShellOrigin::Step,
            interpreter: command_line
                .split(' ')
                .next()
                .unwrap_or_default()
                .to_owned(),
            sh_family,
        };
        let sh_family = |input| {
            Some(ShFamilyShell {
                dialect: ShellDialect::Bash,
                input,
            })
        };
        let shells = [
            command("pwsh", None),
            command(
                "bash -c {0}",
                sh_family(ShellScriptInput::OtherInput(
                    ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString,
                )),
            ),
            command(
                "bash -c 'echo' {0}",
                sh_family(ShellScriptInput::OtherInput(
                    ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath,
                )),
            ),
            command(
                "bash -s {0}",
                sh_family(ShellScriptInput::OtherInput(
                    ShellInputOtherThanTheScriptFile::StandardInput,
                )),
            ),
            command(
                "bash x.sh {0}",
                sh_family(ShellScriptInput::OtherInput(
                    ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath,
                )),
            ),
            command(
                "bash -e",
                sh_family(ShellScriptInput::OtherInput(
                    ShellInputOtherThanTheScriptFile::NoOperand,
                )),
            ),
            command(
                "bash --help {0}",
                sh_family(ShellScriptInput::OtherInput(
                    ShellInputOtherThanTheScriptFile::HelpOrVersionOutput,
                )),
            ),
            command(
                "bash-wrapper -c pass {0}",
                sh_family(ShellScriptInput::OtherInput(
                    ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption,
                )),
            ),
            command(
                "busybox-bash {0}",
                sh_family(ShellScriptInput::OtherInput(
                    ShellInputOtherThanTheScriptFile::UnrecognizedInterpreter,
                )),
            ),
            command(
                "bash ${{ inputs.flags }} {0}",
                sh_family(ShellScriptInput::UndeterminedArguments(
                    UndeterminedShellArguments::Expression,
                )),
            ),
            command(
                "bash -o 'x' {0}",
                sh_family(ShellScriptInput::UndeterminedArguments(
                    UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules,
                )),
            ),
            command(
                "bash --rcfile x {0}",
                sh_family(ShellScriptInput::UndeterminedArguments(
                    UndeterminedShellArguments::OptionOutsideTheInterpreterTable,
                )),
            ),
            command("bash -q {0}", sh_family(ShellScriptInput::InvalidArguments)),
        ];
        let unevaluated_spans_and_reports: Vec<(Vec<UnevaluatedSpan>, Vec<Report>)> = shells
            .into_iter()
            .map(|shell| {
                let result = check("{}", script("echo $1", shell, RunnerPlatform::LinuxOrMacos));
                (result.unevaluated, result.reports)
            })
            .collect();
        let unevaluated = |explanation: &str| {
            (
                vec![UnevaluatedSpan {
                    span: STEP,
                    explanation: explanation.to_owned(),
                }],
                Vec::new(),
            )
        };
        similar_asserts::assert_eq!(
            actual: unevaluated_spans_and_reports,
            expected: [
                unevaluated(r#"cannot check the run scripts under shell "pwsh", a shell other than bash and sh"#),
                unevaluated(r#"cannot check the run scripts under shell "bash -c {0}", where the step passes the script path as the command string"#),
                unevaluated(r#"cannot check the run scripts under shell "bash -c 'echo' {0}", where the shell runs the command string after -c in place of the script"#),
                unevaluated(r#"cannot check the run scripts under shell "bash -s {0}", where the shell reads its commands from standard input"#),
                unevaluated(r#"cannot check the run scripts under shell "bash x.sh {0}", where the shell runs the file named before {0} in place of the script"#),
                unevaluated(r#"cannot check the run scripts under shell "bash -e", whose arguments hold no {0}"#),
                unevaluated(r#"cannot check the run scripts under shell "bash --help {0}", where --help or --version makes the shell exit before the script"#),
                unevaluated(r#"cannot check the run scripts under shell "bash-wrapper -c pass {0}", where an option hands the interpreter a program in place of the script"#),
                unevaluated(r#"cannot check the run scripts under shell "busybox-bash {0}", a shell other than bash and sh"#),
                unevaluated(r#"cannot check the run scripts under shell "bash ${{ inputs.flags }} {0}", whose arguments hold an expression"#),
                unevaluated(r#"cannot check the run scripts under shell "bash -o 'x' {0}" outside Linux and macOS runners, where the program decides the meaning of single quotes"#),
                unevaluated(r#"cannot check the run scripts under shell "bash --rcfile x {0}", whose options lie outside the known options of that shell"#),
                (Vec::new(), Vec::new()),
            ]
        );
    }

    #[test]
    fn the_options_exclude_codes_and_raise_the_minimum_severity_and_an_unknown_key_fails() {
        let unquoted = |options| {
            check(
                options,
                script("echo $1", bash(script_file()), RunnerPlatform::LinuxOrMacos),
            )
        };
        similar_asserts::assert_eq!(
            actual: [
                codes(&unquoted(r#"{"exclude": ["SC2086"]}"#)),
                codes(&unquoted(r#"{"severity": "warning"}"#)),
                codes(&unquoted(r#"{"severity": "info"}"#)),
            ],
            expected: [vec![], vec![], vec!["SC2086"]]
        );
        similar_asserts::assert_eq!(
            actual: unquoted(r#"{"shell": "bash"}"#).failure,
            expected: Some(
                r#"rshellcheck has no option "shell". Its options are "exclude" and "severity""#
                    .to_owned()
            )
        );
    }
}
