use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, RunnerFileReference,
    TokenCursor, block_comment, joined_literals, mention_string_name, open_handle,
    open_runner_file, quoted, runner_file_path, statement_end, tokens,
    tokens_with_interpolated_code, with_newline,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["//"],
    block_comments: &[block_comment("/*", "*/")],
    strings: &[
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
            EscapeStyle::Raw,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "",
            "'",
            "'",
            EscapeStyle::OneCharacter,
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
        super::source_tokens::read_with_unmodelled_call_fallback(
            &cursor,
            index,
            &mut reading,
            &mut bindings,
            |reading, bindings| read_output(&cursor, index, reading, bindings),
        );
    }
    super::source_tokens::writes_in_braced_blocks_are_unknown(&mut reading, &tokens, |header| {
        super::source_tokens::header_declares(header, "func", "main")
    });
    super::source_tokens::writes_in_guarded_statements_are_unknown(&mut reading, &tokens, &[]);
    reading
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
) {
    if !cursor.sequence(index, &["os", "."]) || !cursor.is_punctuation(index + 3, b'(') {
        return;
    }
    let access = match cursor.word(index + 2) {
        Some("Getenv" | "LookupEnv") => EnvironmentVariableAccess::Read,
        Some("Setenv" | "Unsetenv") => EnvironmentVariableAccess::Set,
        Some("Environ" | "ExpandEnv") => {
            reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                cursor.range(index).start..cursor.range(index + 2).end,
            );
            return;
        }
        _ => return,
    };
    let first = cursor
        .arguments(index + 3)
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

fn format_without_verbs(cursor: &TokenCursor<'_>, arguments: &[Range<usize>]) -> WrittenText {
    let [format] = arguments else {
        return WrittenText::Unknown;
    };
    let WrittenText::Literal(format) = cursor.literal_value(format.clone()) else {
        return WrittenText::Unknown;
    };
    let mut text = String::new();
    let mut characters = format.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            text.push(character);
            continue;
        }
        match characters.next() {
            Some('%') => text.push('%'),
            _ => return WrittenText::Unknown,
        }
    }
    WrittenText::Literal(text)
}

fn printed(cursor: &TokenCursor<'_>, function: &str, arguments: &[Range<usize>]) -> WrittenText {
    let values = arguments
        .iter()
        .map(|argument| cursor.literal_value(argument.clone()));
    match function {
        "Println" => with_newline(joined_literals(values, " ")),
        "Print" => joined_literals(values, ""),
        _ => format_without_verbs(cursor, arguments),
    }
}

fn read_output(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    if let Some(variable) = cursor.word(index)
        && variable != "_"
        && !cursor.is_punctuation(index.wrapping_sub(1), b',')
        && (cursor.is_punctuation(index + 1, b',')
            || cursor.sequence(index + 1, &[":", "="])
            || cursor.is_punctuation(index + 1, b'=') && !cursor.is_punctuation(index + 2, b'='))
    {
        let assignment = (index + 1..cursor.tokens.len().min(index + 6)).find(|position| {
            cursor.sequence(*position, &[":", "="]) || cursor.is_punctuation(*position, b'=')
        });
        let Some(assignment) = assignment else {
            return;
        };
        let value_start = if cursor.is_punctuation(assignment, b':') {
            assignment + 2
        } else {
            assignment + 1
        };
        let end = statement_end(cursor, value_start);
        let value = value_start..end;
        let opener = cursor.word(value_start + 2).filter(|opener| {
            cursor.sequence(value_start, &["os", "."]) && matches!(*opener, "OpenFile" | "Create")
        });
        let Some(opener) = opener else {
            match runner_file_path(cursor, reading, bindings, value) {
                Some(file) => bindings.bind(variable, RunnerFileReference::Path(file)),
                None => bindings.unbind(variable),
            }
            return;
        };
        let arguments = cursor
            .arguments(value_start + 3)
            .map(|(arguments, _)| arguments)
            .unwrap_or_default();
        let Some(file) = arguments
            .first()
            .and_then(|path| runner_file_path(cursor, reading, bindings, path.clone()))
        else {
            bindings.unbind(variable);
            return;
        };
        let flags = arguments.get(1).cloned().unwrap_or(0..0);
        let opening = cursor.range(value_start + 2);
        if opener == "Create" || cursor.contains_word(flags.clone(), "O_TRUNC") {
            open_runner_file(
                reading,
                bindings,
                variable,
                file,
                RunnerFileWriteMode::Truncate,
                opening,
            );
        } else {
            if !cursor.contains_word(flags, "O_APPEND") {
                reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    WrittenText::Unknown,
                    opening.clone(),
                );
            }
            open_runner_file(
                reading,
                bindings,
                variable,
                file,
                RunnerFileWriteMode::Append,
                opening,
            );
        }
        return;
    }
    if cursor.sequence(index, &["fmt", "."]) && cursor.is_punctuation(index + 3, b'(') {
        let Some(function) = cursor.word(index + 2) else {
            return;
        };
        let Some((arguments, _)) = cursor.arguments(index + 3) else {
            return;
        };
        let range_of = |arguments: &[Range<usize>]| {
            arguments.first().map_or(cursor.range(index), |first| {
                cursor.source_range(first.clone())
            })
        };
        match function {
            "Println" | "Print" | "Printf" => {
                reading.print(printed(cursor, function, &arguments), range_of(&arguments));
            }
            "Fprintln" | "Fprint" | "Fprintf" => {
                let Some((writer, rest)) = arguments.split_first() else {
                    return;
                };
                let print_function = match function {
                    "Fprintln" => "Println",
                    "Fprint" => "Print",
                    _ => "Printf",
                };
                let text = printed(cursor, print_function, rest);
                let writer_range = cursor.significant_range(writer.clone());
                if cursor.sequence(writer_range.start, &["os", ".", "Stdout"]) {
                    reading.print(text, range_of(rest));
                } else if let Some(file) = open_handle(cursor, reading, bindings, writer.clone()) {
                    reading.write_runner_file(
                        file,
                        RunnerFileWriteMode::Append,
                        text,
                        cursor.source_range(writer.clone()),
                    );
                }
            }
            _ => {}
        }
        return;
    }
    if cursor.sequence(index + 1, &[".", "WriteString", "("])
        && let Some((arguments, _)) = cursor.arguments(index + 3)
        && let Some(first) = arguments.first()
    {
        if cursor.sequence(index.wrapping_sub(2), &["os", "."]) && cursor.is_word(index, "Stdout") {
            reading.print(
                cursor.literal_value(first.clone()),
                cursor.source_range(first.clone()),
            );
        } else if let Some(file) = open_handle(cursor, reading, bindings, index..index + 1) {
            reading.write_runner_file(
                file,
                RunnerFileWriteMode::Append,
                cursor.literal_value(first.clone()),
                cursor.range(index),
            );
        }
    }
}
