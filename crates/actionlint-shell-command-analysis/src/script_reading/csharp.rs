use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, RunnerFileReference,
    TokenCursor, append_marker, block_comment, mention_string_name, open_handle, open_runner_file,
    quoted, runner_file_path, statement_end, tokens, tokens_with_interpolated_code, with_newline,
    write_mode,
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
            "$@",
            "\"",
            "\"",
            EscapeStyle::DoubledQuote,
            InterpolationStyle::Brace,
        ),
        quoted(
            "@$",
            "\"",
            "\"",
            EscapeStyle::DoubledQuote,
            InterpolationStyle::Brace,
        ),
        quoted(
            "@",
            "\"",
            "\"",
            EscapeStyle::DoubledQuote,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "$",
            "\"",
            "\"",
            EscapeStyle::Backslash,
            InterpolationStyle::Brace,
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
        super::source_tokens::header_starts_with(header, &["using", "namespace"])
            || header.iter().any(|token| {
                matches!(
                    &token.kind,
                    super::source_tokens::TokenKind::Word(word)
                        if matches!(word.as_str(), "class" | "struct" | "record" | "Main")
                )
            })
    });
    super::source_tokens::writes_in_guarded_statements_are_unknown(
        &mut reading,
        &tokens,
        &["if", "else", "while", "for", "foreach", "do"],
    );
    reading
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
) {
    if !cursor.sequence(index, &["Environment", "."]) || !cursor.is_punctuation(index + 3, b'(') {
        return;
    }
    let access = match cursor.word(index + 2) {
        Some("GetEnvironmentVariable") => EnvironmentVariableAccess::Read,
        Some("SetEnvironmentVariable") => EnvironmentVariableAccess::Set,
        Some("GetEnvironmentVariables" | "ExpandEnvironmentVariables") => {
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

fn read_output(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    if let Some(variable) = cursor.word(index)
        && cursor.is_punctuation(index + 1, b'=')
        && !cursor.is_punctuation(index + 2, b'=')
    {
        let value_start = index + 2;
        let end = statement_end(cursor, value_start);
        let value = value_start..end;
        let opener = value.clone().find(|position| {
            matches!(
                cursor.word(*position),
                Some("StreamWriter" | "AppendText" | "CreateText")
            ) && cursor.is_punctuation(position + 1, b'(')
        });
        let Some(opener) = opener else {
            match runner_file_path(cursor, reading, bindings, value) {
                Some(file) => bindings.bind(variable, RunnerFileReference::Path(file)),
                None => bindings.unbind(variable),
            }
            return;
        };
        let arguments = cursor
            .arguments(opener + 1)
            .map(|(arguments, _)| arguments)
            .unwrap_or_default();
        let Some(file) = arguments
            .first()
            .and_then(|path| runner_file_path(cursor, reading, bindings, path.clone()))
        else {
            bindings.unbind(variable);
            return;
        };
        let appends = cursor.is_word(opener, "AppendText")
            || cursor.is_word(opener, "StreamWriter")
                && arguments.get(1).is_some_and(|second| {
                    cursor.contains_word(second.clone(), "true")
                        || append_marker(cursor, second.clone())
                });
        open_runner_file(
            reading,
            bindings,
            variable,
            file,
            write_mode(appends),
            cursor.range(value_start),
        );
        return;
    }
    if cursor.sequence(index, &["File", "."])
        && matches!(
            cursor.word(index + 2),
            Some("AppendAllText" | "WriteAllText")
        )
        && let Some((arguments, _)) = cursor.arguments(index + 3)
        && let (Some(path), Some(content)) = (arguments.first(), arguments.get(1))
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        let text = if arguments.len() == 2 {
            cursor.literal_value(content.clone())
        } else {
            WrittenText::Unknown
        };
        reading.write_runner_file(
            file,
            write_mode(cursor.is_word(index + 2, "AppendAllText")),
            text,
            cursor.source_range(path.clone()),
        );
        return;
    }
    let Some(method) = cursor
        .word(index + 2)
        .filter(|_| cursor.is_punctuation(index + 1, b'.'))
    else {
        return;
    };
    let newline = match method {
        "WriteLine" => true,
        "Write" => false,
        _ => return,
    };
    let Some((arguments, _)) = cursor.arguments(index + 3) else {
        return;
    };
    let text = match arguments.as_slice() {
        [] => WrittenText::Literal(String::new()),
        [only] => cursor.literal_value(only.clone()),
        _ => WrittenText::Unknown,
    };
    let text = if newline { with_newline(text) } else { text };
    let range = arguments.first().map_or(cursor.range(index), |first| {
        cursor.source_range(first.clone())
    });
    let standard_output = cursor.is_word(index, "Console")
        || cursor.is_word(index, "Out")
            && cursor.sequence(index.wrapping_sub(2), &["Console", "."]);
    if standard_output {
        reading.print(text, range);
    } else if let Some(file) = open_handle(cursor, reading, bindings, index..index + 1) {
        reading.write_runner_file(file, RunnerFileWriteMode::Append, text, cursor.range(index));
    }
}
