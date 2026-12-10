use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, RunnerFileReference,
    TokenCursor, append_marker, mention_string_name, open_handle, open_runner_file, quoted,
    runner_file_path, statement_end, tokens, write_mode,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["//", "#"],
    block_comments: &[("/*", "*/")],
    strings: &[
        quoted(
            "",
            "'",
            "'",
            EscapeStyle::BackslashBeforeQuoteOrBackslash,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "",
            "\"",
            "\"",
            EscapeStyle::Backslash,
            InterpolationStyle::DollarNameOrParenthesis,
        ),
    ],
    word_sigils: b"$",
    prefixes_are_case_insensitive: false,
};

const OPENING_TAG: &str = "<?php";

const CLOSING_TAG: &str = "?>";

pub(crate) fn read(text: &str) -> ScriptReading {
    let mut reading = ScriptReading::default();
    let mut code = String::with_capacity(text.len());
    let mut position = 0;
    while position < text.len() {
        let rest = &text[position..];
        let Some(opening) = rest.find(OPENING_TAG) else {
            print_template_text(&mut reading, rest, position);
            code.push_str(&" ".repeat(rest.len()));
            break;
        };
        print_template_text(&mut reading, &rest[..opening], position);
        code.push_str(&" ".repeat(opening + OPENING_TAG.len()));
        let code_start = position + opening + OPENING_TAG.len();
        let code_end = text[code_start..]
            .find(CLOSING_TAG)
            .map_or(text.len(), |offset| code_start + offset);
        code.push_str(&text[code_start..code_end]);
        position = code_end;
        if position < text.len() {
            code.push_str(&" ".repeat(CLOSING_TAG.len()));
            position += CLOSING_TAG.len();
            if text[position..].starts_with('\n') {
                code.push(' ');
                position += 1;
            }
        }
    }
    let tokens = tokens(&code, &SYNTAX);
    let cursor = TokenCursor::new(&tokens);
    for index in 0..tokens.len() {
        read_environment_access(&code, &cursor, index, &mut reading);
    }
    let mut bindings = RunnerFileBindings::default();
    for index in 0..tokens.len() {
        read_output(&cursor, index, &mut reading, &mut bindings);
    }
    reading
}

fn print_template_text(reading: &mut ScriptReading, text: &str, start: usize) {
    if !text.is_empty() {
        reading.print(
            WrittenText::Literal(text.to_owned()),
            start..start + text.len(),
        );
    }
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
) {
    if cursor.is_word(index, "eval") && cursor.is_punctuation(index + 1, b'(') {
        reading.unlisted(
            UnlistedEnvironmentReadForm::EvaluatedCode,
            cursor.range(index),
        );
        return;
    }
    if (cursor.is_word(index, "getenv") || cursor.is_word(index, "putenv"))
        && cursor.is_punctuation(index + 1, b'(')
    {
        let Some((arguments, _)) = cursor.arguments(index + 1) else {
            return;
        };
        let Some(first) = arguments.first() else {
            reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                cursor.range(index),
            );
            return;
        };
        let literal = cursor.literal_argument(first.clone());
        let mentioned = match literal {
            Some(literal) if cursor.is_word(index, "putenv") => literal
                .value
                .as_deref()
                .and_then(|value| value.split_once('='))
                .is_some_and(|(name, _)| {
                    let start = literal.content_range.start;
                    reading.mention(
                        name,
                        start..start + name.len(),
                        EnvironmentVariableAccess::Set,
                    );
                    true
                }),
            Some(literal) => {
                mention_string_name(reading, text, literal, EnvironmentVariableAccess::Read)
            }
            None => false,
        };
        if !mentioned {
            reading.unlisted(
                UnlistedEnvironmentReadForm::ComputedName,
                cursor.source_range(first.clone()),
            );
        }
        return;
    }
    if !(cursor.is_word(index, "$_ENV") || cursor.is_word(index, "$_SERVER")) {
        return;
    }
    if !cursor.is_punctuation(index + 1, b'[') {
        reading.unlisted(
            UnlistedEnvironmentReadForm::WholeEnvironment,
            cursor.range(index),
        );
        return;
    }
    match cursor
        .text(index + 2)
        .filter(|_| cursor.is_punctuation(index + 3, b']'))
    {
        Some(literal) => {
            let access = if cursor.is_punctuation(index + 4, b'=')
                && !cursor.is_punctuation(index + 5, b'=')
            {
                EnvironmentVariableAccess::Set
            } else {
                EnvironmentVariableAccess::Read
            };
            if !mention_string_name(reading, text, literal, access) {
                reading.unlisted(
                    UnlistedEnvironmentReadForm::ComputedName,
                    cursor.range(index + 2),
                );
            }
        }
        None => reading.unlisted(
            UnlistedEnvironmentReadForm::ComputedName,
            cursor.range(index).start..cursor.range(index + 1).end,
        ),
    }
}

fn concatenated(cursor: &TokenCursor<'_>, arguments: &[Range<usize>]) -> WrittenText {
    let mut text = String::new();
    for argument in arguments {
        match cursor.literal_value(argument.clone()) {
            WrittenText::Literal(value) => text.push_str(&value),
            WrittenText::Unknown => return WrittenText::Unknown,
        }
    }
    WrittenText::Literal(text)
}

fn read_output(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    if let Some(variable) = cursor.word(index).filter(|word| word.starts_with('$'))
        && cursor.is_punctuation(index + 1, b'=')
        && !cursor.is_punctuation(index + 2, b'=')
    {
        if cursor.is_word(index + 2, "fopen")
            && let Some((arguments, _)) = cursor.arguments(index + 3)
            && let Some(path) = arguments.first()
            && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
        {
            let appends = arguments
                .iter()
                .skip(1)
                .any(|argument| append_marker(cursor, argument.clone()));
            open_runner_file(
                reading,
                bindings,
                variable,
                file,
                write_mode(appends),
                cursor.range(index + 2),
            );
            return;
        }
        let end = statement_end(cursor, index + 2);
        if let Some(file) = runner_file_path(cursor, reading, bindings, index + 2..end) {
            bindings.bind(variable, RunnerFileReference::Path(file));
        }
        return;
    }
    if cursor.is_word(index, "file_put_contents")
        && let Some((arguments, _)) = cursor.arguments(index + 1)
        && let (Some(path), Some(content)) = (arguments.first(), arguments.get(1))
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        let appends = arguments
            .iter()
            .skip(2)
            .any(|argument| append_marker(cursor, argument.clone()));
        reading.write_runner_file(
            file,
            write_mode(appends),
            cursor.literal_value(content.clone()),
            cursor.source_range(path.clone()),
        );
        return;
    }
    if (cursor.is_word(index, "fwrite") || cursor.is_word(index, "fputs"))
        && let Some((arguments, _)) = cursor.arguments(index + 1)
        && let (Some(handle), Some(content)) = (arguments.first(), arguments.get(1))
        && let Some(file) = open_handle(cursor, reading, bindings, handle.clone())
    {
        reading.write_runner_file(
            file,
            RunnerFileWriteMode::Append,
            cursor.literal_value(content.clone()),
            cursor.source_range(handle.clone()),
        );
        return;
    }
    if !(cursor.is_word(index, "echo") || cursor.is_word(index, "print")) {
        return;
    }
    let end = statement_end(cursor, index + 1);
    let mut arguments = Vec::new();
    let mut start = index + 1;
    for position in index + 1..end {
        if cursor.is_punctuation(position, b',') {
            arguments.push(start..position);
            start = position + 1;
        }
    }
    if start < end {
        arguments.push(start..end);
    }
    let range = match (arguments.first(), arguments.last()) {
        (Some(first), Some(last)) => {
            cursor.source_range(first.clone()).start..cursor.source_range(last.clone()).end
        }
        _ => cursor.range(index),
    };
    reading.print(concatenated(cursor, &arguments), range);
}
