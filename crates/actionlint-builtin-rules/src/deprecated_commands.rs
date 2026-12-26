use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::RunScript;
use actionlint_rule_analysis::subjects::RunScriptView;

use crate::run_script_source_span::source_span_of_run_script_bytes;

pub struct DeprecatedCommands;

pub const DEPRECATED_WORKFLOW_COMMAND: RuleCode =
    RuleCode::new("deprecated-workflow-command", Severity::Error).reporting_deprecated_text();

#[derive(Clone, Copy)]
enum EffectOfTheCommand {
    WorksUntilGithubDisablesIt,
    FailsTheStep,
}

struct DeprecatedCommand {
    name: &'static str,
    takes_name_property: bool,
    effect: EffectOfTheCommand,
    file_that_replaces_it: &'static str,
}

/// - the end of `set-output` and `save-state`: [`Constants.cs`, line 201][deprecated]
/// - the disabled `set-env` and `add-path`: [`ActionCommandManager.cs`, lines 257 to 260][disabled]
///
/// [deprecated]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Common/Constants.cs#L201
/// [disabled]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/ActionCommandManager.cs#L257-L260
const DEPRECATED_COMMANDS: [DeprecatedCommand; 4] = [
    DeprecatedCommand {
        name: "set-output",
        takes_name_property: true,
        effect: EffectOfTheCommand::WorksUntilGithubDisablesIt,
        file_that_replaces_it: "$GITHUB_OUTPUT",
    },
    DeprecatedCommand {
        name: "save-state",
        takes_name_property: true,
        effect: EffectOfTheCommand::WorksUntilGithubDisablesIt,
        file_that_replaces_it: "$GITHUB_STATE",
    },
    DeprecatedCommand {
        name: "set-env",
        takes_name_property: true,
        effect: EffectOfTheCommand::FailsTheStep,
        file_that_replaces_it: "$GITHUB_ENV",
    },
    DeprecatedCommand {
        name: "add-path",
        takes_name_property: false,
        effect: EffectOfTheCommand::FailsTheStep,
        file_that_replaces_it: "$GITHUB_PATH",
    },
];

struct UseOfADeprecatedCommand<'script> {
    start: usize,
    command: &'static DeprecatedCommand,
    /// The name that the command sets. `add-path` has none.
    name: Option<&'script str>,
}

impl UseOfADeprecatedCommand<'_> {
    fn wording(&self) -> DiagnosticWording {
        let command = self.command.name;
        let statement = match self.command.effect {
            EffectOfTheCommand::WorksUntilGithubDisablesIt => {
                format!("\"{command}\" is deprecated and GitHub will turn it off")
            }
            EffectOfTheCommand::FailsTheStep => format!(
                "\"{command}\" fails the step unless ACTIONS_ALLOW_UNSECURE_COMMANDS is true"
            ),
        };
        let file = self.command.file_that_replaces_it;
        DiagnosticWording::stating(statement).with_help(match self.name {
            Some(name) => format!("write \"{name}=\" and the value to {file} instead"),
            None => format!("write the path to {file} instead"),
        })
    }
}

impl Rule for DeprecatedCommands {
    type Subject = RunScript;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "deprecated-commands",
        "Report the deprecated set-output, save-state, set-env and add-path workflow commands in run scripts",
        &[&DEPRECATED_WORKFLOW_COMMAND],
    );

    fn check<'project>(
        &self,
        subject: &RunScriptView<'project>,
        _context: &RuleContext<'project, RunScript>,
        report: &mut Reporter,
    ) {
        for found in deprecated_commands_in(&subject.script.text) {
            let span = source_span_of_run_script_bytes(
                subject.step,
                subject.run,
                subject.script,
                found.start..found.start + found.command.name.len(),
            );
            report.report(&DEPRECATED_WORKFLOW_COMMAND, span, found.wording());
        }
    }
}

/// The command shapes follow `deprecatedCommandPattern` in the Go implementation.
///
/// - [`deprecated-commands-scan.go`, line 5][deprecated-command-pattern]
///
/// [deprecated-command-pattern]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/deprecated-commands-scan.go#L5
fn deprecated_commands_in(text: &str) -> Vec<UseOfADeprecatedCommand<'_>> {
    let mut found = Vec::new();
    let mut search_from = 0;
    while let Some(position) = text.get(search_from..).and_then(|rest| rest.find("::")) {
        let start = search_from + position + 2;
        search_from = start;
        let Some(rest) = text.get(start..) else {
            break;
        };
        found.extend(DEPRECATED_COMMANDS.iter().find_map(|command| {
            let after = rest.strip_prefix(command.name)?;
            let name = if command.takes_name_property {
                Some(name_before_a_value(after)?)
            } else {
                starts_a_value(after).then_some(None)?
            };
            Some(UseOfADeprecatedCommand {
                start,
                command,
                name,
            })
        }));
    }
    found
}

/// The name in ` name=NAME::VALUE`.
fn name_before_a_value(after: &str) -> Option<&str> {
    let trimmed = after.trim_start_matches(|character: char| character.is_ascii_whitespace());
    if trimmed.len() == after.len() {
        return None;
    }
    let name_and_rest = trimmed.strip_prefix("name=")?;
    let name_end = name_and_rest
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
        })
        .unwrap_or(name_and_rest.len());
    let (name, rest) = name_and_rest.split_at(name_end);
    (name.starts_with(|first: char| first.is_ascii_alphabetic()) && starts_a_value(rest))
        .then_some(name)
}

fn starts_a_value(rest: &str) -> bool {
    rest.strip_prefix("::")
        .is_some_and(|value| value.starts_with(|first: char| !first.is_whitespace()))
}
