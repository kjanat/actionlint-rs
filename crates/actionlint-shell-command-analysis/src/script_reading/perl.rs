use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, OpenMode, RunnerFileBindings,
    RunnerFileReference, TokenCursor, bind_opened_file, block_comment, mention_string_name,
    open_handle, quoted, runner_file_path, statement_end, tokens, tokens_with_interpolated_code,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["#"],
    block_comments: &[block_comment("\n=pod", "\n=cut")],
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
            InterpolationStyle::PerlSigil,
        ),
    ],
    word_sigils: b"$@%",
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
        super::source_tokens::read_with_unmodelled_call_fallback(
            &cursor,
            index,
            &mut reading,
            &mut bindings,
            |reading, bindings| read_output(&cursor, index, reading, bindings),
        );
    }
    super::source_tokens::writes_in_braced_blocks_are_unknown(&mut reading, &tokens, |_| false);
    super::source_tokens::writes_in_guarded_statements_are_unknown(
        &mut reading,
        &tokens,
        &["if", "unless", "while", "until", "for", "foreach", "and"],
    );
    super::source_tokens::printed_text_is_unknown_with_output_separators(&mut reading, &tokens);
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
    if cursor.is_word(index, "eval") && !cursor.is_punctuation(index + 1, b'{') {
        reading.unlisted(
            UnlistedEnvironmentReadForm::EvaluatedCode,
            cursor.range(index),
        );
        return;
    }
    if cursor.is_word(index, "%ENV") {
        reading.unlisted(
            UnlistedEnvironmentReadForm::WholeEnvironment,
            cursor.range(index),
        );
        return;
    }
    let braced_name = cursor.is_word(index, "ENV")
        && cursor.is_punctuation(index.wrapping_sub(1), b'{')
        && cursor.is_punctuation(index.wrapping_sub(2), b'$');
    if !(cursor.is_word(index, "$ENV") || braced_name) || !cursor.is_punctuation(index + 1, b'{') {
        return;
    }
    let closes = cursor.is_punctuation(index + 3, b'}');
    let access =
        if assigned_at(cursor, index + 4) || cursor.is_word(index.wrapping_sub(1), "delete") {
            EnvironmentVariableAccess::Set
        } else {
            EnvironmentVariableAccess::Read
        };
    let mentioned = closes
        && match (cursor.word(index + 2), cursor.text(index + 2)) {
            (Some(name), _) if !name.starts_with('$') => {
                reading.mention(name, cursor.range(index + 2), access);
                true
            }
            (_, Some(literal)) => mention_string_name(reading, text, literal, access),
            _ => false,
        };
    if !mentioned {
        reading.unlisted(
            UnlistedEnvironmentReadForm::ComputedName,
            cursor.range(index).start..cursor.range(index + 2).end,
        );
    }
}

fn print_arguments(cursor: &TokenCursor<'_>, start: usize) -> Vec<Range<usize>> {
    let (start, end) = if cursor.is_punctuation(start, b'(') {
        match cursor.arguments(start) {
            Some((arguments, _)) => return arguments,
            None => (start, start),
        }
    } else {
        (start, statement_end(cursor, start))
    };
    let mut arguments = Vec::new();
    let mut argument_start = start;
    for index in start..end {
        if cursor.is_punctuation(index, b',') {
            arguments.push(argument_start..index);
            argument_start = index + 1;
        }
    }
    if argument_start < end {
        arguments.push(argument_start..end);
    }
    arguments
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

fn is_a_bareword_filehandle(word: &str) -> bool {
    word.starts_with(|character: char| character.is_ascii_uppercase())
        && word.chars().all(|character| {
            character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
        })
}

fn read_output(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    if cursor.is_word(index, "open") {
        let start = if cursor.is_punctuation(index + 1, b'(') {
            index + 2
        } else {
            index + 1
        };
        let handle_index = if cursor.is_word(start, "my") {
            start + 1
        } else {
            start
        };
        if let Some(handle) = cursor.word(handle_index)
            && cursor.is_punctuation(handle_index + 1, b',')
            && let Some(mode) = cursor
                .text(handle_index + 2)
                .and_then(|mode| mode.value.as_deref())
            && cursor.is_punctuation(handle_index + 3, b',')
        {
            let path_end = statement_end(cursor, handle_index + 4);
            let path_end = (handle_index + 4..path_end)
                .find(|position| {
                    cursor.is_word(*position, "or") || cursor.is_punctuation(*position, b'|')
                })
                .unwrap_or(path_end);
            let mode = match mode.trim() {
                ">>" | "+>>" => OpenMode::Write(RunnerFileWriteMode::Append),
                ">" | "+>" => OpenMode::Write(RunnerFileWriteMode::Truncate),
                "+<" => OpenMode::UnknownWrites,
                _ => OpenMode::ReadOnly,
            };
            match runner_file_path(cursor, reading, bindings, handle_index + 4..path_end) {
                Some(file) => {
                    bind_opened_file(reading, bindings, handle, file, mode, cursor.range(index));
                }
                None => bindings.unbind(handle),
            }
        }
        return;
    }
    let declared = cursor.is_word(index, "my") || cursor.is_word(index, "our");
    let variable_index = if declared { index + 1 } else { index };
    let starts_a_statement = index == 0
        || cursor.is_line_break(index - 1)
        || cursor.is_punctuation(index - 1, b';')
        || cursor.is_punctuation(index - 1, b'{');
    if (declared || starts_a_statement)
        && let Some(variable) = cursor
            .word(variable_index)
            .filter(|word| word.starts_with('$'))
        && cursor.is_punctuation(variable_index + 1, b'=')
        && !cursor.is_punctuation(variable_index + 2, b'=')
        && !cursor.is_punctuation(variable_index + 2, b'~')
    {
        let end = statement_end(cursor, variable_index + 2);
        match runner_file_path(cursor, reading, bindings, variable_index + 2..end) {
            Some(file) => bindings.bind(variable, RunnerFileReference::Path(file)),
            None => bindings.unbind(variable),
        }
        return;
    }
    let (adds_newline, formats) = match cursor.word(index) {
        Some("print") => (false, false),
        Some("say") => (true, false),
        Some("printf") => (false, true),
        _ => return,
    };
    let mut start = index + 1;
    let parenthesized = cursor.is_punctuation(start, b'(');
    if parenthesized {
        start += 1;
    }
    let mut destination_file = None;
    if cursor.is_word(start, "STDERR") {
        return;
    }
    if cursor.is_word(start, "STDOUT") {
        start += 1;
    } else if cursor.is_punctuation(start, b'{') {
        let Some(close) =
            (start + 1..cursor.tokens.len()).find(|index| cursor.is_punctuation(*index, b'}'))
        else {
            return;
        };
        let inside = start + 1..close;
        match open_handle(cursor, reading, bindings, inside.clone()) {
            Some(file) => destination_file = Some(file),
            None if cursor.contains_word(inside, "STDOUT") => {}
            None => return,
        }
        start = close + 1;
    } else if cursor.word(start).is_some_and(is_a_bareword_filehandle)
        && cursor.text(start + 1).is_some()
    {
        return;
    } else if let Some(word) = cursor.word(start)
        && word.starts_with('$')
        && !cursor.is_punctuation(start + 1, b',')
        && !cursor.is_punctuation(start + 1, b';')
    {
        match open_handle(cursor, reading, bindings, start..start + 1) {
            Some(file) => {
                destination_file = Some(file);
                start += 1;
            }
            None if cursor.text(start + 1).is_some() => return,
            None => {}
        }
    }
    let arguments = if parenthesized {
        cursor
            .arguments(index + 1)
            .map(|(arguments, _)| {
                arguments
                    .into_iter()
                    .map(|argument| argument.start.max(start)..argument.end)
                    .filter(|argument| !argument.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    } else {
        print_arguments(cursor, start)
    };
    let mut text = if formats {
        WrittenText::Unknown
    } else {
        concatenated(cursor, &arguments)
    };
    if adds_newline && let WrittenText::Literal(value) = &mut text {
        value.push('\n');
    }
    let range = match (arguments.first(), arguments.last()) {
        (Some(first), Some(last)) => {
            cursor.source_range(first.clone()).start..cursor.source_range(last.clone()).end
        }
        _ => cursor.range(index),
    };
    match destination_file {
        Some(file) => reading.write_runner_file(file, RunnerFileWriteMode::Append, text, range),
        None => reading.print(text, range),
    }
}
