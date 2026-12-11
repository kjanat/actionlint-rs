use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, RunnerFileReference,
    TokenCursor, append_marker, mention_string_name, open_handle, open_runner_file, quoted,
    runner_file_path, statement_end, tokens, tokens_with_interpolated_code, with_newline,
    write_mode,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["//"],
    block_comments: &[("/*", "*/")],
    strings: &[
        quoted(
            "r",
            "##\"",
            "\"##",
            EscapeStyle::Raw,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "r",
            "#\"",
            "\"#",
            EscapeStyle::Raw,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "r",
            "\"",
            "\"",
            EscapeStyle::Raw,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "b",
            "\"",
            "\"",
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
    ],
    word_sigils: &[],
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

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
) {
    let call =
        if cursor.sequence(index, &["env", ":", ":"]) && cursor.is_punctuation(index + 4, b'(') {
            cursor.word(index + 3).map(|function| (function, index + 4))
        } else if matches!(cursor.word(index), Some("env" | "option_env"))
            && cursor.sequence(index + 1, &["!", "("])
            && !cursor.is_punctuation(index.wrapping_sub(1), b':')
        {
            Some(("var", index + 2))
        } else {
            None
        };
    let Some((function, opening)) = call else {
        return;
    };
    let access = match function {
        "var" | "var_os" => EnvironmentVariableAccess::Read,
        "set_var" | "remove_var" => EnvironmentVariableAccess::Set,
        "vars" | "vars_os" => {
            reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                cursor.range(index).start..cursor.range(opening).end,
            );
            return;
        }
        _ => return,
    };
    let first = cursor
        .arguments(opening)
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

fn format_text(cursor: &TokenCursor<'_>, arguments: &[Range<usize>]) -> WrittenText {
    if arguments.len() != 1 {
        return WrittenText::Unknown;
    }
    let WrittenText::Literal(format) = cursor.literal_value(arguments[0].clone()) else {
        return WrittenText::Unknown;
    };
    let mut text = String::new();
    let mut characters = format.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '{' | '}' if characters.peek() == Some(&character) => {
                text.push(character);
                characters.next();
            }
            '{' | '}' => return WrittenText::Unknown,
            other => text.push(other),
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
    if cursor.is_word(index, "let") {
        let variable_index = if cursor.is_word(index + 1, "mut") {
            index + 2
        } else {
            index + 1
        };
        let Some(variable) = cursor.word(variable_index) else {
            return;
        };
        let value_start = (variable_index + 1..cursor.tokens.len())
            .find(|position| cursor.is_punctuation(*position, b'='))
            .unwrap_or(variable_index + 1)
            + 1;
        let end = statement_end(cursor, value_start);
        let value = value_start..end;
        let opens = cursor.contains_word(value.clone(), "OpenOptions")
            || cursor.contains_word(value.clone(), "File");
        let Some(file) = runner_file_path(cursor, reading, bindings, value.clone()) else {
            return;
        };
        if opens {
            let appends = append_marker(cursor, value);
            open_runner_file(
                reading,
                bindings,
                variable,
                file,
                write_mode(appends),
                cursor.range(value_start),
            );
        } else {
            bindings.bind(variable, RunnerFileReference::Path(file));
        }
        return;
    }
    let macro_name = cursor
        .word(index)
        .filter(|_| cursor.sequence(index + 1, &["!", "("]));
    if let Some(name @ ("println" | "print" | "writeln" | "write")) = macro_name
        && !cursor.is_punctuation(index.wrapping_sub(1), b':')
        && let Some((arguments, _)) = cursor.arguments(index + 2)
    {
        let newline = matches!(name, "println" | "writeln");
        let (file, format_arguments) = if name.starts_with("write") {
            let Some((handle, rest)) = arguments.split_first() else {
                return;
            };
            let Some(file) = open_handle(cursor, reading, bindings, handle.clone()) else {
                return;
            };
            (Some(file), rest)
        } else {
            (None, arguments.as_slice())
        };
        let mut text = format_text(cursor, format_arguments);
        if newline {
            text = with_newline(text);
        }
        let range = format_arguments
            .first()
            .map_or(cursor.range(index), |first| {
                cursor.source_range(first.clone())
            });
        match file {
            Some(file) => reading.write_runner_file(file, RunnerFileWriteMode::Append, text, range),
            None => reading.print(text, range),
        }
        return;
    }
    if cursor.sequence(index + 1, &[".", "write_all", "("])
        && let Some(file) = open_handle(cursor, reading, bindings, index..index + 1)
        && let Some((arguments, _)) = cursor.arguments(index + 3)
        && let Some(first) = arguments.first()
    {
        let content = first.start..first.end;
        let content = if cursor.is_punctuation(content.start, b'&') {
            content.start + 1..content.end
        } else {
            content
        };
        reading.write_runner_file(
            file,
            RunnerFileWriteMode::Append,
            cursor.literal_value(content.clone()),
            cursor.range(index),
        );
        return;
    }
    if cursor.sequence(index, &["fs", ":", ":", "write", "("])
        && let Some((arguments, _)) = cursor.arguments(index + 4)
        && let (Some(path), Some(content)) = (arguments.first(), arguments.get(1))
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        reading.write_runner_file(
            file,
            RunnerFileWriteMode::Truncate,
            cursor.literal_value(content.clone()),
            cursor.source_range(path.clone()),
        );
    }
}
