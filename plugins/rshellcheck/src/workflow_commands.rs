use actionlint_plugin_sdk::runner_string_comparison::equals_ordinal_ignore_case;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WorkflowCommandLineProblem {
    UnknownCommand { name: String },
    CommandWithoutClosingSeparator { name: String },
}

/// The runner registers these command names for the steps of a job. It matches a name without
/// case, and it registers `internal-set-repo-path` only for its own plugins.
///
/// - the names: [`ExtensionManager.cs`, lines 43 to 57][names]
/// - `stop-commands`: [`ActionCommandManager.cs`, line 34][stop-commands]
/// - without case: [`ActionCommandManager.cs`, line 25][without-case]
/// - `internal-set-repo-path`: [`ActionCommandManager.cs`, line 42][plugin-command]
///
/// [names]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Common/ExtensionManager.cs#L43-L57
/// [stop-commands]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionCommandManager.cs#L34
/// [without-case]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionCommandManager.cs#L25
/// [plugin-command]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionCommandManager.cs#L42
const REGISTERED_COMMANDS: [&str; 15] = [
    "stop-commands",
    "set-env",
    "set-output",
    "save-state",
    "add-path",
    "add-mask",
    "add-matcher",
    "remove-matcher",
    "warning",
    "error",
    "notice",
    "debug",
    "group",
    "endgroup",
    "echo",
];

const STOP_COMMANDS: &str = "stop-commands";

fn is_registered(name: &str) -> bool {
    REGISTERED_COMMANDS
        .iter()
        .any(|registered| equals_ordinal_ignore_case(registered, name))
}

/// The runner reads each output line of a step in order. After `::stop-commands::TOKEN` it
/// ignores every command until a line `::TOKEN::`.
///
/// - [`ActionCommandManager.cs`, lines 85 to 124][stop-and-resume]
///
/// [stop-and-resume]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionCommandManager.cs#L85-L124
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct WorkflowCommandReader {
    resume_token: Option<String>,
}

struct CommandLine<'line> {
    name: &'line str,
    data: Option<&'line str>,
}

/// The runner trims the leading white space of a line, and reads a command from `::` to the next
/// `::`. A space ends the name. It also reads an older form `##[name properties]data` anywhere
/// in the line.
///
/// - `::name::data`: [`ActionCommand.cs`, lines 62 to 84][current-form]
/// - `##[name]data`: [`ActionCommand.cs`, lines 131 to 154][older-form]
///
/// [current-form]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Common/ActionCommand.cs#L62-L84
/// [older-form]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Common/ActionCommand.cs#L131-L154
fn command_line(line: &str) -> Option<CommandLine<'_>> {
    let rest = line.trim_start().strip_prefix("::")?;
    let (information, data) = match rest.find("::") {
        Some(end) => (&rest[..end], Some(&rest[end + 2..])),
        None => (rest, None),
    };
    let name = information.split(' ').next().unwrap_or(information);
    Some(CommandLine { name, data })
}

fn older_form_command_name(line: &str) -> Option<&str> {
    let start = line.find("##[")? + 3;
    let information = &line[start..][..line[start..].find(']')?];
    Some(information.split(' ').next().unwrap_or(information))
}

/// The runner reads `%25`, `%0D` and `%0A` in the data of a command as `%`, a carriage return and
/// a line feed.
///
/// - [`ActionCommand.cs`, lines 18 to 23][data-escapes]
///
/// [data-escapes]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Common/ActionCommand.cs#L18-L23
fn unescaped_command_data(data: &str) -> String {
    data.replace("%0D", "\r")
        .replace("%0A", "\n")
        .replace("%25", "%")
}

impl WorkflowCommandReader {
    pub(crate) fn read_line(&mut self, line: &str) -> Option<WorkflowCommandLineProblem> {
        let command = command_line(line);
        if let Some(token) = &self.resume_token {
            let resumes_with = |name: &str| equals_ordinal_ignore_case(name, token);
            let resumes = command
                .as_ref()
                .is_some_and(|command| command.data.is_some() && resumes_with(command.name))
                || older_form_command_name(line).is_some_and(resumes_with);
            if resumes {
                self.resume_token = None;
            }
            return None;
        }
        if older_form_command_name(line).is_some_and(is_registered) {
            return None;
        }
        let command = command?;
        if let Some(data) = command.data
            && is_registered(command.name)
        {
            if equals_ordinal_ignore_case(command.name, STOP_COMMANDS) {
                self.resume_token = Some(unescaped_command_data(data));
            }
            return None;
        }
        command_shaped_problem(&command)
    }
}

/// A line that starts like a command and fails to parse prints as text. The problem names the
/// command when the text up to the first `:`, tab, carriage return or line feed holds only
/// letters and `-`.
///
/// - [`workflow.go`, line 34][command-shaped]
///
/// [command-shaped]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/commands/workflow.go#L34
fn command_shaped_problem(command: &CommandLine<'_>) -> Option<WorkflowCommandLineProblem> {
    let name = match command.data {
        Some(_) => command.name,
        None => command
            .name
            .split([':', '\t', '\r', '\n'])
            .next()
            .unwrap_or(command.name),
    };
    let command_shaped = !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphabetic() || character == '-');
    if !command_shaped {
        return None;
    }
    let name = name.to_owned();
    Some(if is_registered(&name) {
        WorkflowCommandLineProblem::CommandWithoutClosingSeparator { name }
    } else {
        WorkflowCommandLineProblem::UnknownCommand { name }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems_of(lines: &[&str]) -> Vec<Option<WorkflowCommandLineProblem>> {
        let mut reader = WorkflowCommandReader::default();
        lines.iter().map(|line| reader.read_line(line)).collect()
    }

    fn unknown(name: &str) -> Option<WorkflowCommandLineProblem> {
        Some(WorkflowCommandLineProblem::UnknownCommand {
            name: name.to_owned(),
        })
    }

    fn unclosed(name: &str) -> Option<WorkflowCommandLineProblem> {
        Some(WorkflowCommandLineProblem::CommandWithoutClosingSeparator {
            name: name.to_owned(),
        })
    }

    #[test]
    fn registered_commands_parse_and_other_command_shapes_are_problems() {
        similar_asserts::assert_eq!(
            actual: problems_of(&[
                "::notice::Up to date",
                "  ::Warning file=a.txt,line=1::text",
                "::endgroup::",
                "::notise::Up to date",
                "::notice:Up to date",
                "::notise:Up to date",
                "::add-mask",
                "::internal-set-repo-path::x",
                "plain text",
                ":: not a command",
                "::1abc::x",
                "::set-output name=a::b ##[warning]x",
                "::notise:: ##[warning]x",
            ]),
            expected: [
                None,
                None,
                None,
                unknown("notise"),
                unclosed("notice"),
                unknown("notise"),
                unclosed("add-mask"),
                unknown("internal-set-repo-path"),
                None,
                None,
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn stop_commands_silence_the_lines_until_the_token() {
        similar_asserts::assert_eq!(
            actual: problems_of(&[
                "::stop-commands::pause%25token",
                "::notise::example",
                "::notice:example",
                "::PAUSE%TOKEN::",
                "::notise::after",
                "::stop-commands::older",
                "::notise::example",
                "##[older]",
                "::notise::after",
            ]),
            expected: [
                None,
                None,
                None,
                None,
                unknown("notise"),
                None,
                None,
                None,
                unknown("notise"),
            ]
        );
    }
}
