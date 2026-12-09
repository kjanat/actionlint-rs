use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunScript, RunScriptView,
};
use actionlint_source_text::{ByteOffset, Span};

pub struct DeprecatedCommands;

pub const DEPRECATED_WORKFLOW_COMMAND: RuleCode = RuleCode {
    name: "deprecated-workflow-command",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct DeprecatedCommand {
    name: &'static str,
    takes_name_property: bool,
    replacement: &'static str,
}

/// GitHub disabled these commands:
/// https://github.blog/changelog/2022-10-11-github-actions-deprecating-save-state-and-set-output-commands/
/// and
/// https://github.blog/changelog/2020-10-01-github-actions-deprecating-set-env-and-add-path-commands/
const DEPRECATED_COMMANDS: [DeprecatedCommand; 4] = [
    DeprecatedCommand {
        name: "set-output",
        takes_name_property: true,
        replacement: "echo \"{name}={value}\" >> \"$GITHUB_OUTPUT\"",
    },
    DeprecatedCommand {
        name: "save-state",
        takes_name_property: true,
        replacement: "echo \"{name}={value}\" >> \"$GITHUB_STATE\"",
    },
    DeprecatedCommand {
        name: "set-env",
        takes_name_property: true,
        replacement: "echo \"{name}={value}\" >> \"$GITHUB_ENV\"",
    },
    DeprecatedCommand {
        name: "add-path",
        takes_name_property: false,
        replacement: "echo \"{path}\" >> \"$GITHUB_PATH\"",
    },
];

impl Rule for DeprecatedCommands {
    type Subject = RunScript;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "deprecated-commands",
        description: "Report the disabled set-output, save-state, set-env and add-path workflow commands in run scripts",
        codes: &[&DEPRECATED_WORKFLOW_COMMAND],
    };

    fn check<'project>(
        &self,
        subject: &RunScriptView<'project>,
        _context: &RuleContext<'project, RunScript>,
        report: &mut Reporter,
    ) {
        let text = &subject.script.text;
        for (start, command) in deprecated_commands_in(text) {
            let end = start + command.name.len();
            let span = ByteOffset::from_usize(start)
                .zip(ByteOffset::from_usize(end))
                .and_then(|(start, end)| Span::new(start, end))
                .and_then(|span| subject.script.source_map.source_span_of(span));
            let Some(span) = span else {
                continue;
            };
            report.report(
                &DEPRECATED_WORKFLOW_COMMAND,
                span,
                DiagnosticWording::stating(format!(
                    "workflow command \"{}\" is disabled on GitHub Actions",
                    command.name
                ))
                .with_help(format!("write `{}` instead", command.replacement)),
            );
        }
    }
}

/// The command shapes follow `deprecatedCommandPattern` in the Go implementation.
///
/// - [`deprecated-commands-scan.go`, line 5][deprecated-command-pattern]
///
/// [deprecated-command-pattern]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/deprecated-commands-scan.go#L5
fn deprecated_commands_in(text: &str) -> Vec<(usize, &'static DeprecatedCommand)> {
    let mut found = Vec::new();
    let mut search_from = 0;
    while let Some(position) = text.get(search_from..).and_then(|rest| rest.find("::")) {
        let start = search_from + position + 2;
        search_from = start;
        let Some(rest) = text.get(start..) else {
            break;
        };
        let command = DEPRECATED_COMMANDS.iter().find(|command| {
            rest.strip_prefix(command.name)
                .is_some_and(|after| command_arguments_match(command, after))
        });
        if let Some(command) = command {
            found.push((start, command));
        }
    }
    found
}

fn command_arguments_match(command: &DeprecatedCommand, after: &str) -> bool {
    let value = if command.takes_name_property {
        let trimmed = after.trim_start_matches(|character: char| character.is_ascii_whitespace());
        if trimmed.len() == after.len() {
            return false;
        }
        let Some(name_and_rest) = trimmed.strip_prefix("name=") else {
            return false;
        };
        let mut characters = name_and_rest.char_indices();
        if !characters
            .next()
            .is_some_and(|(_, first)| first.is_ascii_alphabetic())
        {
            return false;
        }
        let name_end = characters
            .find(|(_, character)| {
                !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
            })
            .map_or(name_and_rest.len(), |(index, _)| index);
        let Some(value) = name_and_rest
            .get(name_end..)
            .and_then(|rest| rest.strip_prefix("::"))
        else {
            return false;
        };
        value
    } else {
        let Some(value) = after.strip_prefix("::") else {
            return false;
        };
        value
    };
    value
        .chars()
        .next()
        .is_some_and(|character| !character.is_whitespace())
}
