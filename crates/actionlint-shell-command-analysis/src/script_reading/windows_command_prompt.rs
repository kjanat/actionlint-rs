use super::source_tokens::template_expression_ranges;
use super::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReading,
    UnlistedEnvironmentReadForm, WrittenText,
};

pub(crate) fn read(text: &str) -> ScriptReading {
    let mut reading = ScriptReading::default();
    let templates = template_expression_ranges(text);
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        read_line(content, line_start, &templates, &mut reading);
        line_start += line.len();
    }
    reading
}

fn read_line(
    line: &str,
    offset: usize,
    templates: &[std::ops::Range<usize>],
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
    read_expansions(line, offset, reading);
    let statement_offset = offset + trimmed_start;
    if lowercase == "set" || lowercase.starts_with("set ") {
        read_set(statement, statement_offset, reading);
        return;
    }
    if !lowercase.starts_with("echo") {
        return;
    }
    let after_echo = &statement[4..];
    let Some(separator) = after_echo
        .bytes()
        .next()
        .filter(|separator| matches!(separator, b' ' | b'.' | b'(' | b'\t'))
    else {
        return;
    };
    let rest = &after_echo[1..];
    let (message, redirection) = match redirection_operator(rest) {
        Some(operator) => (&rest[..operator], Some(&rest[operator..])),
        None => (rest, None),
    };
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
    let (mode, target) = match redirection.strip_prefix(">>") {
        Some(target) => (RunnerFileWriteMode::Append, target),
        None => (RunnerFileWriteMode::Truncate, &redirection[1..]),
    };
    let target_text = target.trim();
    let target_offset = message_offset
        + message.len()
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
/// is text.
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
fn read_expansions(line: &str, offset: usize, reading: &mut ScriptReading) {
    for marker in ['%', '!'] {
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
                    EnvironmentVariableAccess::Read,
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
