use super::source_tokens::template_expression_ranges;
use super::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReading,
    UnlistedEnvironmentReadForm, WrittenText,
};

/// A write on an `if`, `for`, `&&` or `||` line, inside a parenthesized block, after `exit`, or in
/// a script that jumps with `goto` or `call :label` may run any number of times, and its text is
/// unknown.
/// The runner starts `cmd` with `/V:OFF`, so `!NAME!` expands only after `setlocal
/// EnableDelayedExpansion`, until `setlocal DisableDelayedExpansion` or the matching `endlocal`.
///
/// - [`ScriptHandlerHelpers.cs`, line 15][runner-cmd]
/// - [setlocal][setlocal]
///
/// [runner-cmd]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L15
/// [setlocal]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/setlocal
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DelayedExpansion {
    Off,
    On,
    Undetermined,
}

pub(crate) fn read(text: &str) -> ScriptReading {
    let mut reading = ScriptReading::default();
    let templates = template_expression_ranges(text);
    let mut line_start = 0;
    let mut lines_that_may_not_run: Vec<std::ops::Range<usize>> = Vec::new();
    let mut open_blocks = 0_usize;
    let mut after_an_exit = false;
    let mut delayed_expansion = vec![DelayedExpansion::Off];
    let jumps = text.lines().any(|line| {
        let words: Vec<String> = line
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        words.iter().any(|word| word == "goto")
            || words
                .windows(2)
                .any(|pair| pair[0] == "call" && pair[1].starts_with(':'))
    });
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let statement = content.trim_start_matches([' ', '\t', '@']);
        if statement.starts_with(')') {
            open_blocks = open_blocks.saturating_sub(1);
        }
        let lowercase = statement.to_ascii_lowercase();
        let runs_under_a_condition = lowercase.starts_with("if ")
            || lowercase.starts_with("for ")
            || lowercase.contains("&&")
            || lowercase.contains("||");
        let may_not_run = jumps || after_an_exit || open_blocks > 0 || runs_under_a_condition;
        if may_not_run {
            lines_that_may_not_run.push(line_start..line_start + line.len());
        }
        let current = delayed_expansion
            .last()
            .copied()
            .unwrap_or(DelayedExpansion::Undetermined);
        read_line(content, line_start, &templates, current, &mut reading);
        let words: Vec<&str> = lowercase.split_whitespace().collect();
        let local_command = words
            .iter()
            .position(|word| matches!(*word, "setlocal" | "endlocal"));
        let may_not_run = may_not_run || local_command.is_some_and(|position| position > 0);
        match local_command.map(|position| &words[position..]) {
            Some(["setlocal", options @ ..]) => {
                let mut next = current;
                for option in options {
                    match *option {
                        "enabledelayedexpansion" => next = DelayedExpansion::On,
                        "disabledelayedexpansion" => next = DelayedExpansion::Off,
                        _ => {}
                    }
                }
                delayed_expansion.push(if may_not_run && next != current {
                    DelayedExpansion::Undetermined
                } else {
                    next
                });
            }
            Some(["endlocal", ..]) => {
                if delayed_expansion.len() > 1 {
                    let popped = delayed_expansion.pop();
                    if may_not_run && popped != delayed_expansion.last().copied() {
                        delayed_expansion.push(DelayedExpansion::Undetermined);
                    }
                }
            }
            _ => {}
        }
        if lowercase.trim_end().ends_with('(') {
            open_blocks += 1;
        }
        if lowercase == "exit" || lowercase.starts_with("exit ") {
            after_an_exit = true;
        }
        line_start += line.len();
    }
    for write in &mut reading.runner_file_writes {
        if lines_that_may_not_run
            .iter()
            .any(|line| line.contains(&write.destination_byte_range.start))
        {
            write.text = WrittenText::Unknown;
        }
    }
    reading
}

fn read_line(
    line: &str,
    offset: usize,
    templates: &[std::ops::Range<usize>],
    delayed_expansion: DelayedExpansion,
    reading: &mut ScriptReading,
) {
    let trimmed_start = line.len() - line.trim_start_matches([' ', '\t', '@']).len();
    let statement = &line[trimmed_start..];
    let lowercase = statement.to_ascii_lowercase();
    if lowercase.starts_with("rem")
        && !lowercase[3..].starts_with(|character: char| character.is_ascii_alphanumeric())
        || statement.starts_with("::")
    {
        return;
    }
    read_expansions(line, offset, delayed_expansion, reading);
    let statement_offset = offset + trimmed_start;
    if lowercase == "set" || lowercase.starts_with("set ") {
        read_set(statement, statement_offset, reading);
        return;
    }
    if !lowercase.starts_with("echo") {
        write_unknown_text_through_redirections(statement, statement_offset, reading);
        write_unknown_text_through_file_arguments(statement, statement_offset, reading);
        return;
    }
    let after_echo = &statement[4..];
    let Some(separator) = after_echo
        .bytes()
        .next()
        .filter(|separator| matches!(separator, b' ' | b'.' | b'(' | b'\t'))
    else {
        write_unknown_text_through_redirections(statement, statement_offset, reading);
        return;
    };
    let rest = &after_echo[1..];
    let (message, redirection) = match redirection_operator(rest) {
        Some(operator) => (&rest[..operator], Some(&rest[operator..])),
        None => (rest, None),
    };
    let handle = redirection
        .and_then(|_| message.bytes().last())
        .filter(u8::is_ascii_digit);
    let message = match handle {
        Some(_) => &message[..message.len() - 1],
        None => message,
    };
    let redirects_standard_output = !matches!(handle, Some(handle) if handle != b'1');
    let message_offset = statement_offset + 5;
    if separator == b' '
        && redirection.is_none()
        && matches!(message.trim().to_ascii_lowercase().as_str(), "on" | "off")
    {
        return;
    }
    let first_template_after_the_start =
        templates.partition_point(|template| template.start < message_offset);
    let holds_a_template = templates
        .get(first_template_after_the_start)
        .is_some_and(|template| template.start < message_offset + message.len());
    let text = if holds_a_template || message.contains(['%', '!', '^', '<', '|', '&']) {
        WrittenText::Unknown
    } else {
        WrittenText::Literal(format!("{message}\r\n"))
    };
    let message_range = message_offset..message_offset + message.len();
    let Some(redirection) = redirection else {
        reading.print(text, message_range);
        return;
    };
    let handle_length = usize::from(handle.is_some());
    let (text, redirection) = if redirects_standard_output {
        (text, redirection)
    } else {
        reading.print(text, message_range);
        (WrittenText::Literal(String::new()), redirection)
    };
    let (mode, target) = match redirection.strip_prefix(">>") {
        Some(target) => (RunnerFileWriteMode::Append, target),
        None => (RunnerFileWriteMode::Truncate, &redirection[1..]),
    };
    let target_text = target.trim();
    let target_offset = message_offset
        + message.len()
        + handle_length
        + (redirection.len() - target.len())
        + (target.len() - target.trim_start().len());
    let unquoted = target_text
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(target_text);
    if let Some(file) = unquoted
        .strip_prefix('%')
        .and_then(|inner| inner.strip_suffix('%'))
        .and_then(runner_file_named_without_case)
    {
        reading.write_runner_file(
            file,
            mode,
            text,
            target_offset..target_offset + target_text.len(),
        );
    }
}

/// cmd reads `^` as an escape and `"` as the start or end of a quoted part, and a `>` in either
/// is text. A digit right before `>` names the handle that the redirection takes, and `2>`
/// redirects only the standard error of `echo`.
///
/// - [Redirecting error messages from Command Prompt][handles]
///
/// [handles]: https://learn.microsoft.com/en-us/troubleshoot/cpp/redirecting-error-command-prompt
///
/// - [cmd][cmd]
///
/// [cmd]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd
fn redirection_operator(text: &str) -> Option<usize> {
    let mut quoted = false;
    let mut escaped = false;
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'^' if !quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'>' if !quoted => return Some(index),
            _ => {}
        }
    }
    None
}

fn write_unknown_text_through_redirections(
    statement: &str,
    offset: usize,
    reading: &mut ScriptReading,
) {
    let mut position = 0;
    while let Some(operator) = redirection_operator(&statement[position..]) {
        let operator_start = position + operator;
        let mode = if statement[operator_start..].starts_with(">>") {
            RunnerFileWriteMode::Append
        } else {
            RunnerFileWriteMode::Truncate
        };
        let after_operator = operator_start
            + match mode {
                RunnerFileWriteMode::Append => 2,
                RunnerFileWriteMode::Truncate => 1,
            };
        let target_start = after_operator
            + (statement[after_operator..].len() - statement[after_operator..].trim_start().len());
        let rest = &statement[target_start..];
        let target_length = match rest.strip_prefix('"') {
            Some(inner) => inner.find('"').map_or(rest.len(), |closing| closing + 2),
            None => rest
                .find(|character: char| {
                    character.is_whitespace() || matches!(character, '&' | '|' | '<' | '>' | ')')
                })
                .unwrap_or(rest.len()),
        };
        let target_text = &rest[..target_length];
        let unquoted = target_text
            .strip_prefix('"')
            .and_then(|inner| inner.strip_suffix('"'))
            .unwrap_or(target_text);
        if let Some(file) = unquoted
            .strip_prefix('%')
            .and_then(|inner| inner.strip_suffix('%'))
            .and_then(runner_file_named_without_case)
        {
            reading.write_runner_file(
                file,
                mode,
                WrittenText::Unknown,
                offset + target_start..offset + target_start + target_length,
            );
        }
        position = (target_start + target_length).max(after_operator);
    }
}

/// Commands that read, print or test the files that they name and leave their text as it is.
const COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS: [&str; 14] = [
    "type", "findstr", "find", "more", "dir", "if", "for", "rem", "set", "cd", "pushd", "exit",
    "goto", "call",
];

/// A command outside [`COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS`] that names a runner file as an
/// argument, such as `copy` or `move`, writes unknown text to it.
fn write_unknown_text_through_file_arguments(
    statement: &str,
    offset: usize,
    reading: &mut ScriptReading,
) {
    let mut position = 0;
    let mut words = statement.split_ascii_whitespace().map(|word| {
        let start = position + statement[position..].find(word).unwrap_or(0);
        position = start + word.len();
        (start, word)
    });
    let Some((_, name)) = words.next() else {
        return;
    };
    if COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS.contains(&name.to_ascii_lowercase().as_str()) {
        return;
    }
    let mut after_a_redirection = false;
    for (start, word) in words {
        let redirection_target = after_a_redirection || word.starts_with('>');
        after_a_redirection = word.ends_with('>');
        let unquoted = word
            .strip_prefix('"')
            .and_then(|inner| inner.strip_suffix('"'))
            .unwrap_or(word);
        if let Some(file) = unquoted
            .strip_prefix('%')
            .and_then(|inner| inner.strip_suffix('%'))
            .and_then(runner_file_named_without_case)
            .filter(|_| !redirection_target)
        {
            reading.write_runner_file(
                file,
                RunnerFileWriteMode::Append,
                WrittenText::Unknown,
                offset + start..offset + start + word.len(),
            );
        }
    }
}

/// Windows matches the names of environment variables without case.
fn runner_file_named_without_case(name: &str) -> Option<RunnerFile> {
    RunnerFile::ALL
        .into_iter()
        .find(|file| file.variable_name().eq_ignore_ascii_case(name))
}

/// `%NAME:~start,length%` and `%NAME:old=new%` read `NAME`.
///
/// - [CMD variable substring][substring]
/// - [CMD variable edit and replace][replace]
///
/// [substring]: https://ss64.com/nt/syntax-substring.html
/// [replace]: https://ss64.com/nt/syntax-replace.html
fn read_expansions(
    line: &str,
    offset: usize,
    delayed_expansion: DelayedExpansion,
    reading: &mut ScriptReading,
) {
    for (marker, access) in [
        ('%', Some(EnvironmentVariableAccess::Read)),
        (
            '!',
            match delayed_expansion {
                DelayedExpansion::Off => None,
                DelayedExpansion::On => Some(EnvironmentVariableAccess::Read),
                DelayedExpansion::Undetermined => Some(EnvironmentVariableAccess::OtherForm),
            },
        ),
    ] {
        let Some(access) = access else {
            continue;
        };
        let mut position = 0;
        while let Some(start) = line[position..].find(marker).map(|found| position + found) {
            let Some(length) = line[start + 1..].find(marker) else {
                break;
            };
            let expansion = &line[start + 1..start + 1 + length];
            let name = expansion
                .split_once(':')
                .map_or(expansion, |(name, _)| name);
            let plain_name = !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'));
            if plain_name {
                reading.mention(
                    name,
                    offset + start + 1..offset + start + 1 + name.len(),
                    access,
                );
                position = start + length + 2;
            } else {
                position = start + 1;
            }
        }
    }
}

fn read_set(statement: &str, offset: usize, reading: &mut ScriptReading) {
    let arguments = statement[3..].trim_start();
    let arguments_offset = offset + (statement.len() - arguments.len());
    if let Some(expression) = arguments
        .strip_prefix("/a")
        .or_else(|| arguments.strip_prefix("/A"))
    {
        let expression_offset = arguments_offset + 2;
        read_arithmetic(expression, expression_offset, reading);
        return;
    }
    let (arguments, arguments_offset) = match arguments
        .strip_prefix("/p")
        .or_else(|| arguments.strip_prefix("/P"))
    {
        Some(rest) => {
            let rest_trimmed = rest.trim_start();
            (
                rest_trimmed,
                arguments_offset + (arguments.len() - rest_trimmed.len()),
            )
        }
        None => (arguments, arguments_offset),
    };
    let (assignment, assignment_offset) = match arguments.strip_prefix('"') {
        Some(inner) => (inner, arguments_offset + 1),
        None => (arguments, arguments_offset),
    };
    match assignment.find('=') {
        Some(equals) if equals > 0 => {
            let name = assignment[..equals].trim_end();
            reading.mention(
                name,
                assignment_offset..assignment_offset + name.len(),
                EnvironmentVariableAccess::Set,
            );
        }
        _ => reading.unlisted(
            UnlistedEnvironmentReadForm::EnvironmentListingCommand,
            offset..offset + statement.len(),
        ),
    }
}

const ARITHMETIC_ASSIGNMENT_OPERATORS: [&str; 11] = [
    "<<=", ">>=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "=",
];

/// `set /a` reads every name in its expression that it does not assign, without `%` around it.
///
/// - [set][set]
///
/// [set]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/set_1
fn read_arithmetic(expression: &str, offset: usize, reading: &mut ScriptReading) {
    let bytes = expression.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_digit() {
            index += bytes[index..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphanumeric())
                .count();
            continue;
        }
        if !(byte.is_ascii_alphabetic() || byte == b'_') {
            index += 1;
            continue;
        }
        let end = index
            + bytes[index..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                .count();
        let after = expression[end..].trim_start();
        let assigns = ARITHMETIC_ASSIGNMENT_OPERATORS
            .iter()
            .any(|operator| after.starts_with(operator));
        reading.mention(
            &expression[index..end],
            offset + index..offset + end,
            if assigns {
                EnvironmentVariableAccess::Set
            } else {
                EnvironmentVariableAccess::Read
            },
        );
        index = end;
    }
}
