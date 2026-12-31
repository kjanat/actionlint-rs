mod errexit_status;
mod options;
mod rshellcheck_run;
mod run_script_check;
mod script_fixes;
mod startup_line;
mod template_variants;

use actionlint_sdk::CheckInput;
use actionlint_sdk::Plugin;
use actionlint_sdk::PluginRules;
use actionlint_sdk::Reporter;
use actionlint_sdk::Rule;
use actionlint_sdk::RuleCodeFamily;
use actionlint_sdk::RuleMetadata;
use actionlint_sdk::types::RunScript;

use crate::errexit_status::ErrexitStatus;
use crate::options::parse_options;
use crate::run_script_check::check_run_script;

const PLUGIN_NAME: &str = "rshellcheck";

const SHELLCHECK_CODES: RuleCodeFamily = RuleCodeFamily { prefix: "SC" };

struct ShellCheckRunScripts;

impl Rule for ShellCheckRunScripts {
    type Subject = actionlint_sdk::RunScript;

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

actionlint_sdk::export_plugin!(RshellcheckPlugin);

#[cfg(test)]
mod tests {
    use actionlint_sdk::check_plugin_rule;
    use actionlint_sdk::types::CheckResult;
    use actionlint_sdk::types::Document;
    use actionlint_sdk::types::DocumentKind;
    use actionlint_sdk::types::FixApplicability;
    use actionlint_sdk::types::Occurrence;
    use actionlint_sdk::types::OperatingSystem;
    use actionlint_sdk::types::Report;
    use actionlint_sdk::types::ScriptEnvironment;
    use actionlint_sdk::types::Severity;
    use actionlint_sdk::types::ShFamilyShell;
    use actionlint_sdk::types::ShellCommand;
    use actionlint_sdk::types::ShellDialect;
    use actionlint_sdk::types::ShellInputOtherThanTheScriptFile;
    use actionlint_sdk::types::ShellOption;
    use actionlint_sdk::types::ShellOptionGroup;
    use actionlint_sdk::types::ShellOrigin;
    use actionlint_sdk::types::ShellScriptInput;
    use actionlint_sdk::types::SourceSegment;
    use actionlint_sdk::types::SourceSegmentKind;
    use actionlint_sdk::types::Span;
    use actionlint_sdk::types::TextRange;
    use actionlint_sdk::types::UndeterminedShellArguments;
    use actionlint_sdk::types::UnevaluatedSpan;

    use super::*;

    const STEP: Span = Span { start: 0, end: 30 };

    pub(crate) fn bash(input: ShellScriptInput) -> ShellCommand {
        ShellCommand {
            language: "bash".to_owned(),
            invocation: "bash -e {0}".to_owned(),
            successful_status_reads: None,
            command_line: "bash".to_owned(),
            origin: ShellOrigin::RunnerDefault,
            interpreter: "bash".to_owned(),
            sh_family: Some(ShFamilyShell {
                dialect: ShellDialect::Bash,
                input,
            }),
        }
    }

    pub(crate) fn script(text: &str, shell: ShellCommand, platform: OperatingSystem) -> RunScript {
        let length = u32::try_from(text.len()).unwrap();
        RunScript {
            step: actionlint_sdk::types::StepContext {
                span: STEP,
                line: 1,
                id: None,
                name: None,
                owner: actionlint_sdk::types::StepOwner::CompositeAction,
                called_through: Vec::new(),
                environment: ScriptEnvironment {
                    runtime_names: vec!["foo".to_owned()],
                    variables: Vec::new(),
                    unknown_names: Vec::new(),
                },
            },
            runner: actionlint_sdk::types::Runner {
                labels: Vec::new(),
                labels_complete: false,
                group: None,
                hosting: actionlint_sdk::types::RunnerHosting::Undetermined,
                os: platform,
            },
            templates: Vec::new(),
            source: actionlint_sdk::types::Script {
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
            },
            shell,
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
    fn finding_reports_shellcheck_code_and_severity_at_document_span() {
        similar_asserts::assert_eq!(
            actual: check(
                "{}",
                script("echo $1", bash(script_file()), OperatingSystem::LinuxOrMacos)
            ),
            expected: CheckResult {
                reports: vec![Report {
                    code: "SC2086".to_owned(),
                    severity: Some(Severity::Information),
                    origin: Span { start: 15, end: 17 },
                    reported_through: Vec::new(),
                    message: "Double quote to prevent globbing and word splitting.".to_owned(),
                    help: None,
                    fixes: Vec::new(),
                }],
                unevaluated: Vec::new(),
                failure: None,
            }
        );
    }

    #[test]
    fn parser_diagnostics_follow_the_library_and_user_exclusions() {
        let broken = |options| {
            check(
                options,
                script(
                    "echo $1; echo don't",
                    bash(script_file()),
                    OperatingSystem::LinuxOrMacos,
                ),
            )
        };
        let full = broken("{}");
        similar_asserts::assert_eq!(actual: codes(&full), expected: ["SC1009", "SC1073", "SC1072"]);
        similar_asserts::assert_eq!(actual: full.reports[1].origin, expected: Span { start: 27, end: 27 });
        similar_asserts::assert_eq!(actual: codes(&broken(r#"{"exclude":["SC1073"]}"#)), expected: ["SC1009", "SC1072"]);
        let excluded = broken(r#"{"exclude":["SC1009", "SC1073", "SC1072"]}"#);
        similar_asserts::assert_eq!(
            actual: (codes(&excluded), excluded.unevaluated.clone()),
            expected: (Vec::<&str>::new(), vec![UnevaluatedSpan {
                span: STEP,
                explanation: "cannot check a run script that ShellCheck can't read".to_owned(),
            }])
        );
    }

    fn fix_documents(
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
            OperatingSystem::LinuxOrMacos,
        );
        script.source.span = Span {
            start: value_start,
            end: u32::try_from(document_text.trim_end().len()).unwrap(),
        };
        script.source.segments[0].document = Span {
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
    fn shellcheck_fix_matches_run_value_scalar_style() {
        let fix = |fixed: &str| {
            vec![(
                "SC2086".to_owned(),
                "Apply the ShellCheck fix of SC2086".to_owned(),
                FixApplicability::NeedsReview,
                fixed.to_owned(),
            )]
        };
        similar_asserts::assert_eq!(
            actual: fix_documents("- run: echo $file\n", "echo $file"),
            expected: fix("- run: echo \"$file\"\n")
        );
        similar_asserts::assert_eq!(
            actual: fix_documents("- run: \"echo $file\"\n", "echo $file"),
            expected: fix("- run: \"echo \\\"$file\\\"\"\n")
        );
        similar_asserts::assert_eq!(
            actual: fix_documents("- run: 'echo $file'\n", "echo $file"),
            expected: fix("- run: 'echo \"$file\"'\n")
        );
    }

    #[test]
    fn environment_names_export_on_linux_and_macos_only() {
        let assignment = |platform| check("{}", script("foo=1", bash(script_file()), platform));
        similar_asserts::assert_eq!(
            actual: [
                codes(&assignment(OperatingSystem::LinuxOrMacos)),
                codes(&assignment(OperatingSystem::Windows)),
                codes(&assignment(OperatingSystem::Undetermined)),
            ],
            expected: [vec![], vec!["SC2034"], vec!["SC2034"]]
        );
    }

    #[test]
    fn shell_command_options_reach_rshellcheck() {
        let errexit = ShellScriptInput::ScriptFile(vec![ShellOption {
            group: ShellOptionGroup::Set,
            name: "errexit".to_owned(),
            enabled: true,
        }]);
        let change_directory = |input| {
            check(
                "{}",
                script("cd build", bash(input), OperatingSystem::LinuxOrMacos),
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
    fn rshellcheck_marks_uncheckable_script_unevaluated_with_reason() {
        let command = |command_line: &str, sh_family| ShellCommand {
            language: command_line.split_whitespace().next().unwrap().to_owned(),
            invocation: command_line.to_owned(),
            successful_status_reads: None,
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
                let result = check(
                    "{}",
                    script("echo $1", shell, OperatingSystem::LinuxOrMacos),
                );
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
    fn options_exclude_codes_raise_minimum_severity_and_reject_unknown_keys() {
        let unquoted = |options| {
            check(
                options,
                script(
                    "echo $1",
                    bash(script_file()),
                    OperatingSystem::LinuxOrMacos,
                ),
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
