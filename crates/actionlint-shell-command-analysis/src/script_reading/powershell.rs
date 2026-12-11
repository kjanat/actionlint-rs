use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, RunnerFileReference,
    TokenCursor, mention_string_name, quoted, runner_file_path, tokens,
    tokens_with_interpolated_code, write_mode,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["#"],
    block_comments: &[("<#", "#>")],
    strings: &[
        quoted(
            "@",
            "'\n",
            "\n'@",
            EscapeStyle::Raw,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "@",
            "\"\n",
            "\n\"@",
            EscapeStyle::Backtick,
            InterpolationStyle::DollarNameOrParenthesis,
        ),
        quoted(
            "",
            "'",
            "'",
            EscapeStyle::DoubledQuote,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "",
            "\"",
            "\"",
            EscapeStyle::Backtick,
            InterpolationStyle::DollarNameOrParenthesis,
        ),
    ],
    word_sigils: b"$",
    prefixes_are_case_insensitive: false,
};

pub(crate) fn read(text: &str) -> ScriptReading {
    let tokens = tokens(text, &SYNTAX);
    let cursor = TokenCursor::new(&tokens);
    let mut reading = ScriptReading::default();
    let code_tokens = tokens_with_interpolated_code(text, &SYNTAX);
    let code_cursor = TokenCursor::new(&code_tokens);
    for index in 0..code_tokens.len() {
        read_environment_access(text, &code_cursor, index, &mut reading);
    }
    let mut bindings = RunnerFileBindings::default();
    let mut start = 0;
    for index in 0..=tokens.len() {
        if index == tokens.len()
            || cursor.is_line_break(index)
            || cursor.is_punctuation(index, b';')
        {
            if start < index {
                read_statement(&cursor, start..index, &mut reading, &mut bindings);
            }
            start = index + 1;
        }
    }
    reading
}

fn assigned_at(cursor: &TokenCursor<'_>, index: usize) -> bool {
    cursor.is_punctuation(index, b'=') && !cursor.is_punctuation(index + 1, b'=')
}

fn command_name(cursor: &TokenCursor<'_>, index: usize) -> Option<String> {
    let first = cursor.word(index)?;
    if cursor.is_punctuation(index + 1, b'-')
        && let Some(second) = cursor.word(index + 2)
        && cursor.range(index).end == cursor.range(index + 1).start
        && cursor.range(index + 1).end == cursor.range(index + 2).start
    {
        return Some(format!("{first}-{second}").to_ascii_lowercase());
    }
    Some(first.to_ascii_lowercase())
}

fn command_name_length(cursor: &TokenCursor<'_>, index: usize) -> usize {
    match command_name(cursor, index) {
        Some(name) if name.contains('-') => 3,
        Some(_) => 1,
        None => 0,
    }
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
) {
    if matches!(
        command_name(cursor, index).as_deref(),
        Some("invoke-expression" | "iex")
    ) {
        reading.unlisted(
            UnlistedEnvironmentReadForm::EvaluatedCode,
            cursor.range(index),
        );
        return;
    }
    if matches!(
        command_name(cursor, index).as_deref(),
        Some("get-childitem" | "gci" | "dir" | "ls" | "get-item")
    ) {
        let after = index + command_name_length(cursor, index);
        if cursor.is_word_ignoring_case(after, "env") && cursor.is_punctuation(after + 1, b':') {
            reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                cursor.range(index).start..cursor.range(after + 1).end,
            );
        }
        return;
    }
    if cursor.is_word_ignoring_case(index, "$env") && cursor.is_punctuation(index + 1, b':') {
        match cursor.word(index + 2) {
            Some(name) if cursor.range(index + 1).end == cursor.range(index + 2).start => {
                let access = if assigned_at(cursor, index + 3) {
                    EnvironmentVariableAccess::Set
                } else {
                    EnvironmentVariableAccess::Read
                };
                reading.mention(name, cursor.range(index + 2), access);
            }
            _ => reading.unlisted(
                UnlistedEnvironmentReadForm::ComputedName,
                cursor.range(index).start..cursor.range(index + 1).end,
            ),
        }
        return;
    }
    if cursor.sequence(index, &["$", "{"])
        && cursor.is_word_ignoring_case(index + 2, "env")
        && cursor.is_punctuation(index + 3, b':')
        && let Some(name) = cursor.word(index + 4)
        && cursor.is_punctuation(index + 5, b'}')
    {
        let access = if assigned_at(cursor, index + 6) {
            EnvironmentVariableAccess::Set
        } else {
            EnvironmentVariableAccess::Read
        };
        reading.mention(name, cursor.range(index + 4), access);
        return;
    }
    if cursor.is_word_ignoring_case(index, "Environment")
        && cursor.is_punctuation(index + 1, b']')
        && cursor.sequence(index + 2, &[":", ":"])
        && cursor.is_punctuation(index + 5, b'(')
    {
        let Some(method) = cursor.word(index + 4) else {
            return;
        };
        let access = if method.eq_ignore_ascii_case("GetEnvironmentVariable") {
            EnvironmentVariableAccess::Read
        } else if method.eq_ignore_ascii_case("SetEnvironmentVariable") {
            EnvironmentVariableAccess::Set
        } else if method.eq_ignore_ascii_case("GetEnvironmentVariables")
            || method.eq_ignore_ascii_case("ExpandEnvironmentVariables")
        {
            reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                cursor.range(index).start..cursor.range(index + 4).end,
            );
            return;
        } else {
            return;
        };
        let first = cursor
            .arguments(index + 5)
            .and_then(|(arguments, _)| arguments.first().cloned());
        let mentioned = first
            .clone()
            .and_then(|first| cursor.literal_argument(first))
            .is_some_and(|literal| mention_string_name(reading, text, literal, access));
        if !mentioned {
            reading.unlisted(
                UnlistedEnvironmentReadForm::ComputedName,
                first.map_or(cursor.range(index), |first| cursor.source_range(first)),
            );
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputCommand {
    WriteOutput,
    WriteHost,
    BareValue,
}

fn redirection(
    cursor: &TokenCursor<'_>,
    range: &Range<usize>,
) -> Option<(usize, RunnerFileWriteMode)> {
    for index in range.clone() {
        if !cursor.is_punctuation(index, b'>') {
            continue;
        }
        if cursor.range(index).start > 0
            && cursor
                .word(index.wrapping_sub(1))
                .is_some_and(|word| word.bytes().all(|byte| byte.is_ascii_digit()))
            && cursor.range(index - 1).end == cursor.range(index).start
        {
            return None;
        }
        return Some(if cursor.is_punctuation(index + 1, b'>') {
            (index, RunnerFileWriteMode::Append)
        } else {
            (index, RunnerFileWriteMode::Truncate)
        });
    }
    None
}

fn parameter_value(
    cursor: &TokenCursor<'_>,
    range: &Range<usize>,
    names: &[&str],
) -> Option<Range<usize>> {
    for index in range.clone() {
        if cursor.is_punctuation(index, b'-')
            && let Some(word) = cursor.word(index + 1)
            && names.iter().any(|name| word.eq_ignore_ascii_case(name))
        {
            let value_start = index + 2;
            let value_end = (value_start..range.end)
                .find(|position| {
                    *position > value_start
                        && cursor.is_punctuation(*position, b'-')
                        && cursor.word(position + 1).is_some()
                })
                .unwrap_or(range.end);
            return Some(value_start..value_end);
        }
    }
    None
}

fn has_switch(cursor: &TokenCursor<'_>, range: &Range<usize>, name: &str) -> bool {
    range.clone().any(|index| {
        cursor.is_punctuation(index, b'-') && cursor.is_word_ignoring_case(index + 1, name)
    })
}

fn positional_values(cursor: &TokenCursor<'_>, range: Range<usize>) -> Vec<usize> {
    let mut values = Vec::new();
    let mut index = range.start;
    while index < range.end {
        if cursor.is_punctuation(index, b'-') && cursor.word(index + 1).is_some() {
            index += 2;
            continue;
        }
        values.push(index);
        index += 1;
    }
    values
}

fn literal_values(cursor: &TokenCursor<'_>, indices: &[usize]) -> Vec<WrittenText> {
    indices
        .iter()
        .map(|index| match cursor.text(*index) {
            Some(literal) => literal
                .value
                .clone()
                .map_or(WrittenText::Unknown, WrittenText::Literal),
            None => match cursor.word(*index) {
                Some(word) if !word.starts_with('$') => WrittenText::Literal(word.to_owned()),
                _ => WrittenText::Unknown,
            },
        })
        .collect()
}

fn lines_of(values: Vec<WrittenText>, separator: Option<&str>, newline: bool) -> WrittenText {
    let mut text = String::new();
    for (position, value) in values.into_iter().enumerate() {
        let WrittenText::Literal(value) = value else {
            return WrittenText::Unknown;
        };
        match separator {
            Some(separator) if position > 0 => text.push_str(separator),
            Some(_) => {}
            None => {
                if position > 0 {
                    text.push('\n');
                }
            }
        }
        text.push_str(&value);
    }
    if newline {
        text.push('\n');
    }
    WrittenText::Literal(text)
}

fn read_statement(
    cursor: &TokenCursor<'_>,
    statement: Range<usize>,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    let start = statement.start;
    if let Some(variable) = cursor.word(start).filter(|word| word.starts_with('$'))
        && cursor.is_punctuation(start + 1, b'=')
        && !cursor.is_punctuation(start + 2, b'=')
    {
        match runner_file_path(cursor, reading, bindings, start + 2..statement.end) {
            Some(file) => bindings.bind(variable, RunnerFileReference::Path(file)),
            None => bindings.unbind(variable),
        }
        return;
    }
    let pipe = (statement.clone()).find(|index| cursor.is_punctuation(*index, b'|'));
    let producer = start..pipe.unwrap_or(statement.end);
    let name = command_name(cursor, start);
    let command = match name.as_deref() {
        Some("write-output" | "echo" | "write") => Some(OutputCommand::WriteOutput),
        Some("write-host") => Some(OutputCommand::WriteHost),
        Some("add-content" | "set-content" | "ac" | "sc") => {
            write_content_command(cursor, &producer, reading, bindings, name.as_deref());
            return;
        }
        _ if cursor.text(start).is_some() => Some(OutputCommand::BareValue),
        _ => None,
    };
    let Some(command) = command else {
        return;
    };
    let arguments_start = match command {
        OutputCommand::BareValue => start,
        OutputCommand::WriteOutput | OutputCommand::WriteHost => {
            start + command_name_length(cursor, start)
        }
    };
    let redirected = redirection(cursor, &producer);
    let arguments_end = redirected.map_or(producer.end, |(index, _)| index);
    let values = positional_values(cursor, arguments_start..arguments_end);
    let no_newline = has_switch(cursor, &producer, "NoNewline");
    let text = match command {
        OutputCommand::WriteHost => {
            lines_of(literal_values(cursor, &values), Some(" "), !no_newline)
        }
        OutputCommand::WriteOutput | OutputCommand::BareValue => {
            lines_of(literal_values(cursor, &values), None, true)
        }
    };
    let range = match (values.first(), values.last()) {
        (Some(first), Some(last)) => cursor.range(*first).start..cursor.range(*last).end,
        _ => cursor.range(start),
    };
    if let Some((operator, mode)) = redirected {
        let target_start = match mode {
            RunnerFileWriteMode::Append => operator + 2,
            RunnerFileWriteMode::Truncate => operator + 1,
        };
        if let Some(file) = runner_file_path(cursor, reading, bindings, target_start..producer.end)
        {
            reading.write_runner_file(
                file,
                mode,
                text,
                cursor.source_range(target_start..producer.end),
            );
        }
        return;
    }
    let Some(pipe) = pipe else {
        reading.print(text, range);
        return;
    };
    let consumer = pipe + 1..statement.end;
    let consumer_name = command_name(cursor, consumer.start);
    match consumer_name.as_deref() {
        Some("out-file") => {
            let path = parameter_value(cursor, &consumer, &["FilePath", "Path"]).or_else(|| {
                positional_values(
                    cursor,
                    consumer.start + command_name_length(cursor, consumer.start)..consumer.end,
                )
                .first()
                .map(|index| *index..*index + 1)
            });
            if let Some(path) = path
                && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
            {
                let mode = write_mode(has_switch(cursor, &consumer, "Append"));
                reading.write_runner_file(file, mode, text, cursor.source_range(path));
            }
        }
        Some("add-content" | "set-content" | "ac" | "sc") => {
            let path = parameter_value(cursor, &consumer, &["Path", "LiteralPath"]).or_else(|| {
                positional_values(
                    cursor,
                    consumer.start + command_name_length(cursor, consumer.start)..consumer.end,
                )
                .first()
                .map(|index| *index..*index + 1)
            });
            if let Some(path) = path
                && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
            {
                let appends = matches!(consumer_name.as_deref(), Some("add-content" | "ac"));
                reading.write_runner_file(
                    file,
                    write_mode(appends),
                    text,
                    cursor.source_range(path),
                );
            }
        }
        _ => {}
    }
}

fn write_content_command(
    cursor: &TokenCursor<'_>,
    command: &Range<usize>,
    reading: &mut ScriptReading,
    bindings: &RunnerFileBindings,
    name: Option<&str>,
) {
    let arguments = command.start + command_name_length(cursor, command.start)..command.end;
    let positional = positional_values(cursor, arguments);
    let path = parameter_value(cursor, command, &["Path", "LiteralPath"])
        .or_else(|| positional.first().map(|index| *index..*index + 1));
    let value = parameter_value(cursor, command, &["Value"])
        .or_else(|| positional.get(1).map(|index| *index..*index + 1));
    let (Some(path), Some(value)) = (path, value) else {
        return;
    };
    let Some(file) = runner_file_path(cursor, reading, bindings, path.clone()) else {
        return;
    };
    let values: Vec<usize> = value
        .clone()
        .filter(|index| !cursor.is_punctuation(*index, b','))
        .collect();
    let text = lines_of(literal_values(cursor, &values), None, true);
    let appends = matches!(name, Some("add-content" | "ac"));
    reading.write_runner_file(file, write_mode(appends), text, cursor.source_range(path));
}
