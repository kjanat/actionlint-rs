use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, QuotedStringSyntax, RunnerFileBindings,
    RunnerFileReference, TokenCursor, append_marker, joined_literals, mention_string_name,
    open_handle, open_runner_file, quoted, runner_file_path, statement_end, tokens,
    tokens_with_interpolated_code, write_mode,
};
use super::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReading,
    UnlistedEnvironmentReadForm, WrittenText,
};

const fn plain(prefix: &'static str, quote: &'static str) -> QuotedStringSyntax {
    quoted(
        prefix,
        quote,
        quote,
        EscapeStyle::Backslash,
        InterpolationStyle::NoInterpolation,
    )
}

const fn raw(prefix: &'static str, quote: &'static str) -> QuotedStringSyntax {
    quoted(
        prefix,
        quote,
        quote,
        EscapeStyle::Raw,
        InterpolationStyle::NoInterpolation,
    )
}

const fn formatted(prefix: &'static str, quote: &'static str) -> QuotedStringSyntax {
    quoted(
        prefix,
        quote,
        quote,
        EscapeStyle::Backslash,
        InterpolationStyle::Brace,
    )
}

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["#"],
    block_comments: &[],
    strings: &[
        raw("rb", "\"\"\""),
        raw("rb", "'''"),
        raw("rb", "\""),
        raw("rb", "'"),
        raw("br", "\""),
        raw("br", "'"),
        formatted("fr", "\""),
        formatted("fr", "'"),
        formatted("rf", "\""),
        formatted("rf", "'"),
        raw("r", "\"\"\""),
        raw("r", "'''"),
        raw("r", "\""),
        raw("r", "'"),
        formatted("f", "\"\"\""),
        formatted("f", "'''"),
        formatted("f", "\""),
        formatted("f", "'"),
        plain("b", "\""),
        plain("b", "'"),
        plain("u", "\""),
        plain("u", "'"),
        plain("", "\"\"\""),
        plain("", "'''"),
        plain("", "\""),
        plain("", "'"),
    ],
    word_sigils: &[],
    prefixes_are_case_insensitive: true,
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

fn environment_object_end(cursor: &TokenCursor<'_>, index: usize) -> Option<usize> {
    if cursor.sequence(index, &["os", ".", "environ"])
        && !cursor.is_punctuation(index.wrapping_sub(1), b'.')
    {
        return Some(index + 3);
    }
    if cursor.is_word(index, "environ") && !cursor.is_punctuation(index.wrapping_sub(1), b'.') {
        return Some(index + 1);
    }
    None
}

fn assigned_at(cursor: &TokenCursor<'_>, index: usize) -> bool {
    cursor.is_punctuation(index, b'=') && !cursor.is_punctuation(index + 1, b'=')
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
) {
    if (cursor.is_word(index, "eval") || cursor.is_word(index, "exec"))
        && cursor.is_punctuation(index + 1, b'(')
        && !cursor.is_punctuation(index.wrapping_sub(1), b'.')
    {
        reading.unlisted(
            UnlistedEnvironmentReadForm::EvaluatedCode,
            cursor.range(index),
        );
        return;
    }
    if cursor.sequence(index, &["os", ".", "getenv", "("])
        || cursor.sequence(index, &["os", ".", "putenv", "("])
        || cursor.sequence(index, &["os", ".", "unsetenv", "("])
    {
        let access = if cursor.is_word(index + 2, "getenv") {
            EnvironmentVariableAccess::Read
        } else {
            EnvironmentVariableAccess::Set
        };
        mention_first_argument(text, cursor, index + 3, access, reading);
        return;
    }
    let Some(end) = environment_object_end(cursor, index) else {
        return;
    };
    if cursor.is_punctuation(end, b'[') {
        match cursor
            .text(end + 1)
            .filter(|_| cursor.is_punctuation(end + 2, b']'))
        {
            Some(literal) => {
                let deleted = cursor.is_word(index.wrapping_sub(1), "del");
                let access = if deleted || assigned_at(cursor, end + 3) {
                    EnvironmentVariableAccess::Set
                } else {
                    EnvironmentVariableAccess::Read
                };
                if !mention_string_name(reading, text, literal, access) {
                    reading.unlisted(
                        UnlistedEnvironmentReadForm::ComputedName,
                        cursor.range(end + 1),
                    );
                }
            }
            None => reading.unlisted(
                UnlistedEnvironmentReadForm::ComputedName,
                cursor.range(index).start..cursor.range(end).end,
            ),
        }
        return;
    }
    if cursor.is_punctuation(end, b'.') && cursor.is_punctuation(end + 2, b'(') {
        let access = match cursor.word(end + 1) {
            Some("get") => Some(EnvironmentVariableAccess::Read),
            Some("setdefault" | "pop") => Some(EnvironmentVariableAccess::Set),
            _ => None,
        };
        if let Some(access) = access {
            mention_first_argument(text, cursor, end + 2, access, reading);
            return;
        }
    }
    reading.unlisted(
        UnlistedEnvironmentReadForm::WholeEnvironment,
        cursor.range(index).start..cursor.range(end - 1).end,
    );
}

fn mention_first_argument(
    text: &str,
    cursor: &TokenCursor<'_>,
    opening: usize,
    access: EnvironmentVariableAccess,
    reading: &mut ScriptReading,
) {
    let Some((arguments, _)) = cursor.arguments(opening) else {
        return;
    };
    let Some(first) = arguments.first() else {
        reading.unlisted(
            UnlistedEnvironmentReadForm::ComputedName,
            cursor.range(opening),
        );
        return;
    };
    let mentioned = cursor
        .literal_argument(first.clone())
        .is_some_and(|literal| mention_string_name(reading, text, literal, access));
    if !mentioned {
        reading.unlisted(
            UnlistedEnvironmentReadForm::ComputedName,
            cursor.source_range(first.clone()),
        );
    }
}

fn opened_file(
    cursor: &TokenCursor<'_>,
    reading: &ScriptReading,
    bindings: &RunnerFileBindings,
    open: usize,
) -> Option<(RunnerFile, RunnerFileWriteMode, usize)> {
    if !cursor.is_word(open, "open") || !cursor.is_punctuation(open + 1, b'(') {
        return None;
    }
    let (arguments, after) = cursor.arguments(open + 1)?;
    let file = runner_file_path(cursor, reading, bindings, arguments.first()?.clone())?;
    let appends = arguments
        .iter()
        .skip(1)
        .any(|argument| append_marker(cursor, argument.clone()));
    Some((file, write_mode(appends), after))
}

fn read_output(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    if cursor.is_word(index, "with")
        && let Some((file, mode, after)) = opened_file(cursor, reading, bindings, index + 1)
        && cursor.is_word(after, "as")
        && let Some(handle) = cursor.word(after + 1)
    {
        open_runner_file(
            reading,
            bindings,
            handle,
            file,
            mode,
            cursor.range(index + 1),
        );
        return;
    }
    if let Some(variable) = cursor.word(index)
        && cursor.is_punctuation(index + 1, b'=')
        && !cursor.is_punctuation(index + 2, b'=')
        && !cursor.is_punctuation(index.wrapping_sub(1), b'.')
    {
        if let Some((file, mode, _)) = opened_file(cursor, reading, bindings, index + 2) {
            open_runner_file(
                reading,
                bindings,
                variable,
                file,
                mode,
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
    if !cursor.is_word(index.wrapping_sub(1), "with")
        && !cursor.is_punctuation(index.wrapping_sub(1), b'=')
        && let Some((file, mode, after)) = opened_file(cursor, reading, bindings, index)
        && cursor.sequence(after, &[".", "write", "("])
        && let Some((arguments, _)) = cursor.arguments(after + 2)
        && let Some(first) = arguments.first()
    {
        reading.write_runner_file(
            file,
            mode,
            cursor.literal_value(first.clone()),
            cursor.range(index).start..cursor.range(after - 1).end,
        );
        return;
    }
    if cursor.sequence(index, &["sys", ".", "stdout", ".", "write", "("])
        && let Some((arguments, _)) = cursor.arguments(index + 5)
        && let Some(first) = arguments.first()
    {
        reading.print(
            cursor.literal_value(first.clone()),
            cursor.source_range(first.clone()),
        );
        return;
    }
    if cursor.sequence(index + 1, &[".", "write", "("])
        && let Some(file) = open_handle(cursor, reading, bindings, index..index + 1)
        && let Some((arguments, _)) = cursor.arguments(index + 3)
        && let Some(first) = arguments.first()
    {
        reading.write_runner_file(
            file,
            RunnerFileWriteMode::Append,
            cursor.literal_value(first.clone()),
            cursor.range(index),
        );
        return;
    }
    if cursor.is_word(index, "print")
        && cursor.is_punctuation(index + 1, b'(')
        && !cursor.is_punctuation(index.wrapping_sub(1), b'.')
        && let Some((arguments, _)) = cursor.arguments(index + 1)
    {
        print_call(cursor, reading, bindings, index, &arguments);
    }
}

fn keyword_argument<'cursor>(
    cursor: &TokenCursor<'cursor>,
    argument: &Range<usize>,
) -> Option<(&'cursor str, Range<usize>)> {
    let significant = cursor.significant_range(argument.clone());
    let keyword = cursor.word(significant.start)?;
    if !cursor.is_punctuation(significant.start + 1, b'=') {
        return None;
    }
    Some((keyword, significant.start + 2..significant.end))
}

enum PrintDestination {
    StandardOutput,
    RunnerFile(RunnerFile),
    Elsewhere,
}

fn print_call(
    cursor: &TokenCursor<'_>,
    reading: &mut ScriptReading,
    bindings: &RunnerFileBindings,
    index: usize,
    arguments: &[Range<usize>],
) {
    let mut separator = WrittenText::Literal(" ".to_owned());
    let mut end = WrittenText::Literal("\n".to_owned());
    let mut destination = PrintDestination::StandardOutput;
    let mut values = Vec::new();
    let mut range: Option<Range<usize>> = None;
    for argument in arguments {
        match keyword_argument(cursor, argument) {
            Some(("sep", value)) => separator = cursor.literal_value(value),
            Some(("end", value)) => end = cursor.literal_value(value),
            Some(("file", value)) => {
                let significant = cursor.significant_range(value.clone());
                destination = if cursor.sequence(significant.start, &["sys", ".", "stdout"]) {
                    PrintDestination::StandardOutput
                } else {
                    match open_handle(cursor, reading, bindings, value) {
                        Some(file) => PrintDestination::RunnerFile(file),
                        None => PrintDestination::Elsewhere,
                    }
                };
            }
            Some(_) => {}
            None => {
                let source = cursor.source_range(argument.clone());
                range = Some(match range {
                    Some(existing) => existing.start..source.end,
                    None => source,
                });
                values.push(cursor.literal_value(argument.clone()));
            }
        }
    }
    let text = match (separator, end) {
        (WrittenText::Literal(separator), WrittenText::Literal(end)) => {
            match joined_literals(values, &separator) {
                WrittenText::Literal(mut text) => {
                    text.push_str(&end);
                    WrittenText::Literal(text)
                }
                WrittenText::Unknown => WrittenText::Unknown,
            }
        }
        _ => WrittenText::Unknown,
    };
    let range = range.unwrap_or_else(|| cursor.range(index));
    match destination {
        PrintDestination::StandardOutput => reading.print(text, range),
        PrintDestination::RunnerFile(file) => {
            reading.write_runner_file(file, RunnerFileWriteMode::Append, text, range);
        }
        PrintDestination::Elsewhere => {}
    }
}
