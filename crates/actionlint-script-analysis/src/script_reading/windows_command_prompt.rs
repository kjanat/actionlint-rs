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
    if !(lowercase.starts_with("echo") && statement.len() > 4) {
        return;
    }
    let after_echo = &statement[4..];
    let (separator, rest) = after_echo.split_at(1);
    if !matches!(separator, " " | "." | "(" | "\t") {
        return;
    }
    let (message, redirection) = match rest.find('>') {
        Some(operator) => (&rest[..operator], Some(&rest[operator..])),
        None => (rest, None),
    };
    let message_offset = statement_offset + 5;
    if separator == " "
        && redirection.is_none()
        && matches!(message.trim().to_ascii_lowercase().as_str(), "on" | "off")
    {
        return;
    }
    let holds_a_template = templates.iter().any(|template| {
        message_offset <= template.start && template.start < message_offset + message.len()
    });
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
        .and_then(RunnerFile::named)
    {
        reading.write_runner_file(
            file,
            mode,
            text,
            target_offset..target_offset + target_text.len(),
        );
    }
}

fn read_expansions(line: &str, offset: usize, reading: &mut ScriptReading) {
    for marker in ['%', '!'] {
        let mut position = 0;
        while let Some(start) = line[position..].find(marker).map(|found| position + found) {
            let Some(length) = line[start + 1..].find(marker) else {
                break;
            };
            let name = &line[start + 1..start + 1 + length];
            let plain_name = !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'));
            if plain_name {
                reading.mention(
                    name,
                    offset + start + 1..offset + start + 1 + length,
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
    let (arguments, arguments_offset) = match arguments
        .strip_prefix("/a")
        .or_else(|| arguments.strip_prefix("/p"))
        .or_else(|| arguments.strip_prefix("/A"))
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
