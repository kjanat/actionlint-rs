use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, RunnerFileReference,
    TokenCursor, append_marker, mention_string_name, open_handle, open_runner_file, quoted,
    runner_file_path, statement_end, tokens, tokens_with_interpolated_code, write_mode,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["#"],
    block_comments: &[("=begin", "=end")],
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
            InterpolationStyle::HashBrace,
        ),
    ],
    word_sigils: b"$@",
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
    for index in 0..tokens.len() {
        read_output(&cursor, index, &mut reading, &mut bindings);
    }
    reading
}

fn assigned_at(cursor: &TokenCursor<'_>, index: usize) -> bool {
    cursor.is_punctuation(index, b'=')
        && !cursor.is_punctuation(index + 1, b'=')
        && !cursor.is_punctuation(index + 1, b'~')
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
) {
    if cursor.is_word(index, "eval") && !cursor.is_punctuation(index.wrapping_sub(1), b'.') {
        reading.unlisted(
            UnlistedEnvironmentReadForm::EvaluatedCode,
            cursor.range(index),
        );
        return;
    }
    if !cursor.is_word(index, "ENV") || cursor.is_punctuation(index.wrapping_sub(1), b':') {
        return;
    }
    if cursor.is_punctuation(index + 1, b'[') {
        match cursor
            .text(index + 2)
            .filter(|_| cursor.is_punctuation(index + 3, b']'))
        {
            Some(literal) => {
                let access = if assigned_at(cursor, index + 4) {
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
        return;
    }
    if cursor.is_punctuation(index + 1, b'.') {
        let access = match cursor.word(index + 2) {
            Some("fetch" | "key" | "include" | "has_key") => Some(EnvironmentVariableAccess::Read),
            Some("delete" | "store") => Some(EnvironmentVariableAccess::Set),
            _ => None,
        };
        if let Some(access) = access {
            let argument = if cursor.is_punctuation(index + 3, b'(') {
                index + 4
            } else if cursor.is_punctuation(index + 3, b'?')
                && cursor.is_punctuation(index + 4, b'(')
            {
                index + 5
            } else {
                index + 3
            };
            let mentioned = cursor
                .text(argument)
                .is_some_and(|literal| mention_string_name(reading, text, literal, access));
            if !mentioned {
                reading.unlisted(
                    UnlistedEnvironmentReadForm::ComputedName,
                    cursor.range(index).start..cursor.range(index + 2).end,
                );
            }
            return;
        }
    }
    reading.unlisted(
        UnlistedEnvironmentReadForm::WholeEnvironment,
        cursor.range(index),
    );
}

fn call_arguments(cursor: &TokenCursor<'_>, after_name: usize) -> Vec<Range<usize>> {
    if cursor.is_punctuation(after_name, b'(') {
        return cursor
            .arguments(after_name)
            .map(|(arguments, _)| arguments)
            .unwrap_or_default();
    }
    let end = statement_end(cursor, after_name);
    let mut arguments = Vec::new();
    let mut start = after_name;
    for index in after_name..end {
        if cursor.is_punctuation(index, b',') {
            arguments.push(start..index);
            start = index + 1;
        }
    }
    if start < end {
        arguments.push(start..end);
    }
    arguments
}

fn printed_text(
    cursor: &TokenCursor<'_>,
    arguments: &[Range<usize>],
    adds_newlines: bool,
) -> WrittenText {
    let mut text = String::new();
    for argument in arguments {
        let WrittenText::Literal(value) = cursor.literal_value(argument.clone()) else {
            return WrittenText::Unknown;
        };
        text.push_str(&value);
        if adds_newlines && !value.ends_with('\n') {
            text.push('\n');
        }
    }
    if adds_newlines && arguments.is_empty() {
        text.push('\n');
    }
    WrittenText::Literal(text)
}

fn arguments_range(
    cursor: &TokenCursor<'_>,
    arguments: &[Range<usize>],
    fallback: Range<usize>,
) -> Range<usize> {
    match (arguments.first(), arguments.last()) {
        (Some(first), Some(last)) => {
            cursor.source_range(first.clone()).start..cursor.source_range(last.clone()).end
        }
        _ => fallback,
    }
}

fn read_output(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    if cursor.sequence(index, &["File", ".", "open", "("])
        && let Some((arguments, after)) = cursor.arguments(index + 3)
        && let Some(path) = arguments.first()
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        let mode = write_mode(
            arguments
                .iter()
                .skip(1)
                .any(|argument| append_marker(cursor, argument.clone())),
        );
        let block_start = if cursor.is_punctuation(after, b'{') || cursor.is_word(after, "do") {
            after + 1
        } else {
            return;
        };
        if cursor.is_punctuation(block_start, b'|')
            && let Some(handle) = cursor.word(block_start + 1)
        {
            open_runner_file(
                reading,
                bindings,
                handle,
                file,
                mode,
                cursor.range(index + 2),
            );
        }
        return;
    }
    if cursor.sequence(index, &["File", ".", "write", "("])
        && let Some((arguments, _)) = cursor.arguments(index + 3)
        && let (Some(path), Some(content)) = (arguments.first(), arguments.get(1))
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        let mode = write_mode(
            arguments
                .iter()
                .skip(2)
                .any(|argument| append_marker(cursor, argument.clone())),
        );
        reading.write_runner_file(
            file,
            mode,
            cursor.literal_value(content.clone()),
            cursor.source_range(path.clone()),
        );
        return;
    }
    if let Some(variable) = cursor.word(index)
        && cursor.is_punctuation(index + 1, b'=')
        && !cursor.is_punctuation(index + 2, b'=')
        && !cursor.is_punctuation(index.wrapping_sub(1), b'.')
    {
        let end = statement_end(cursor, index + 2);
        if let Some(file) = runner_file_path(cursor, reading, bindings, index + 2..end) {
            bindings.bind(variable, RunnerFileReference::Path(file));
        }
        return;
    }
    if let Some(file) = open_handle(cursor, reading, bindings, index..index + 1) {
        let call = if cursor.is_punctuation(index + 1, b'.') {
            cursor.word(index + 2).map(|method| (method, index + 3))
        } else if cursor.is_punctuation(index + 1, b'<') && cursor.is_punctuation(index + 2, b'<') {
            Some(("write", index + 3))
        } else {
            None
        };
        if let Some((method, after_name)) = call {
            let arguments = call_arguments(cursor, after_name);
            let text = match method {
                "puts" => printed_text(cursor, &arguments, true),
                "write" | "print" => printed_text(cursor, &arguments, false),
                _ => return,
            };
            reading.write_runner_file(file, RunnerFileWriteMode::Append, text, cursor.range(index));
        }
        return;
    }
    let receiver_is_standard_output = cursor.is_punctuation(index.wrapping_sub(1), b'.')
        && matches!(
            cursor.word(index.wrapping_sub(2)),
            Some("$stdout" | "STDOUT")
        );
    let bare_call = !cursor.is_punctuation(index.wrapping_sub(1), b'.');
    if !(bare_call || receiver_is_standard_output) {
        return;
    }
    let adds_newlines = match cursor.word(index) {
        Some("puts") => true,
        Some("print") => false,
        _ => return,
    };
    let arguments = call_arguments(cursor, index + 1);
    let range = arguments_range(cursor, &arguments, cursor.range(index));
    reading.print(printed_text(cursor, &arguments, adds_newlines), range);
}
