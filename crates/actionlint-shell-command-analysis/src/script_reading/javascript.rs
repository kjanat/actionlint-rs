use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, RunnerFileReference,
    TokenCursor, append_marker, joined_literals, mention_string_name, quoted, runner_file_path,
    statement_end, tokens, tokens_with_interpolated_code, with_newline, write_mode,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["//"],
    block_comments: &[("/*", "*/")],
    strings: &[
        quoted(
            "",
            "'",
            "'",
            EscapeStyle::Backslash,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "",
            "\"",
            "\"",
            EscapeStyle::Backslash,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "",
            "`",
            "`",
            EscapeStyle::Backslash,
            InterpolationStyle::DollarBrace,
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
    for index in 0..tokens.len() {
        read_output(&cursor, index, &mut reading, &mut bindings);
    }
    reading
}

fn environment_object_end(cursor: &TokenCursor<'_>, index: usize) -> Option<usize> {
    let spread = index >= 3 && cursor.sequence(index - 3, &[".", ".", "."]);
    if cursor.is_punctuation(index.wrapping_sub(1), b'.') && !spread {
        return None;
    }
    if cursor.sequence(index, &["process", ".", "env"])
        || cursor.sequence(index, &["Bun", ".", "env"])
    {
        return Some(index + 3);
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
    if cursor.is_word(index, "eval") && cursor.is_punctuation(index + 1, b'(')
        || cursor.sequence(index, &["new", "Function", "("])
    {
        reading.unlisted(
            UnlistedEnvironmentReadForm::EvaluatedCode,
            cursor.range(index),
        );
        return;
    }
    if cursor.sequence(index, &["Deno", ".", "env", "."]) && cursor.is_punctuation(index + 5, b'(')
    {
        let access = match cursor.word(index + 4) {
            Some("get" | "has") => EnvironmentVariableAccess::Read,
            Some("set" | "delete") => EnvironmentVariableAccess::Set,
            Some("toObject") => {
                reading.unlisted(
                    UnlistedEnvironmentReadForm::WholeEnvironment,
                    cursor.range(index).start..cursor.range(index + 4).end,
                );
                return;
            }
            _ => return,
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
        return;
    }
    let Some(end) = environment_object_end(cursor, index) else {
        return;
    };
    if cursor.is_punctuation(end, b'.')
        && let Some(name) = cursor.word(end + 1)
    {
        let access =
            if assigned_at(cursor, end + 2) || cursor.is_word(index.wrapping_sub(1), "delete") {
                EnvironmentVariableAccess::Set
            } else {
                EnvironmentVariableAccess::Read
            };
        reading.mention(name, cursor.range(end + 1), access);
        return;
    }
    if cursor.is_punctuation(end, b'[') {
        match cursor
            .text(end + 1)
            .filter(|_| cursor.is_punctuation(end + 2, b']'))
        {
            Some(literal) => {
                let access = if assigned_at(cursor, end + 3)
                    || cursor.is_word(index.wrapping_sub(1), "delete")
                {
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
    if cursor.is_punctuation(index.wrapping_sub(1), b'=')
        && cursor.is_punctuation(index.wrapping_sub(2), b'}')
        && read_destructured_names(text, cursor, index - 2, reading)
    {
        return;
    }
    reading.unlisted(
        UnlistedEnvironmentReadForm::WholeEnvironment,
        cursor.range(index).start..cursor.range(end - 1).end,
    );
}

fn read_destructured_names(
    text: &str,
    cursor: &TokenCursor<'_>,
    closing: usize,
    reading: &mut ScriptReading,
) -> bool {
    let mut depth = 0;
    let mut opening = None;
    for index in (0..=closing).rev() {
        if cursor.is_punctuation(index, b'}') {
            depth += 1;
        } else if cursor.is_punctuation(index, b'{') {
            depth -= 1;
            if depth == 0 {
                opening = Some(index);
                break;
            }
        }
    }
    let Some(opening) = opening else {
        return false;
    };
    let Some((properties, _)) = cursor.arguments(opening) else {
        return false;
    };
    for property in properties {
        let property = cursor.significant_range(property);
        if cursor.sequence(property.start, &[".", ".", "."]) {
            reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                cursor.source_range(property),
            );
            continue;
        }
        if let Some(name) = cursor.word(property.start) {
            reading.mention(
                name,
                cursor.range(property.start),
                EnvironmentVariableAccess::Read,
            );
        } else if let Some(literal) = cursor.text(property.start) {
            mention_string_name(reading, text, literal, EnvironmentVariableAccess::Read);
        } else {
            reading.unlisted(
                UnlistedEnvironmentReadForm::ComputedName,
                cursor.source_range(property),
            );
        }
    }
    true
}

enum FileWriteCall {
    Appends,
    TruncatesUnlessAskedToAppend,
}

fn read_output(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    if matches!(cursor.word(index), Some("const" | "let" | "var"))
        && let Some(variable) = cursor.word(index + 1)
        && cursor.is_punctuation(index + 2, b'=')
    {
        let end = statement_end(cursor, index + 3);
        if let Some(file) = runner_file_path(cursor, reading, bindings, index + 3..end) {
            bindings.bind(variable, RunnerFileReference::Path(file));
        }
        return;
    }
    if cursor.sequence(index, &["console", "."])
        && matches!(cursor.word(index + 2), Some("log" | "info" | "debug"))
        && let Some((arguments, _)) = cursor.arguments(index + 3)
    {
        let range = arguments_range(cursor, &arguments).unwrap_or_else(|| cursor.range(index));
        let values = arguments
            .iter()
            .map(|argument| cursor.literal_value(argument.clone()));
        reading.print(with_newline(joined_literals(values, " ")), range);
        return;
    }
    if cursor.sequence(index, &["process", ".", "stdout", ".", "write", "("])
        && let Some((arguments, _)) = cursor.arguments(index + 5)
        && let Some(first) = arguments.first()
    {
        reading.print(
            cursor.literal_value(first.clone()),
            cursor.source_range(first.clone()),
        );
        return;
    }
    let call = match cursor.word(index) {
        Some("appendFileSync" | "appendFile") => FileWriteCall::Appends,
        Some("writeFileSync" | "writeFile" | "writeTextFileSync" | "writeTextFile" | "write") => {
            FileWriteCall::TruncatesUnlessAskedToAppend
        }
        _ => return,
    };
    let opening = index + 1;
    if !cursor.is_punctuation(opening, b'(') {
        return;
    }
    let Some((arguments, _)) = cursor.arguments(opening) else {
        return;
    };
    let (Some(path), Some(content)) = (arguments.first(), arguments.get(1)) else {
        return;
    };
    let Some(file) = runner_file_path(cursor, reading, bindings, path.clone()) else {
        return;
    };
    let mode = match call {
        FileWriteCall::Appends => RunnerFileWriteMode::Append,
        FileWriteCall::TruncatesUnlessAskedToAppend => write_mode(
            arguments
                .iter()
                .skip(2)
                .any(|argument| append_marker(cursor, argument.clone())),
        ),
    };
    reading.write_runner_file(
        file,
        mode,
        cursor.literal_value(content.clone()),
        cursor.source_range(path.clone()),
    );
}

fn arguments_range(cursor: &TokenCursor<'_>, arguments: &[Range<usize>]) -> Option<Range<usize>> {
    let first = arguments.first()?;
    let last = arguments.last()?;
    Some(cursor.source_range(first.clone()).start..cursor.source_range(last.clone()).end)
}
