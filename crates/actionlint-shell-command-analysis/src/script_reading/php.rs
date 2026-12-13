use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, OpenMode, RunnerFileBindings,
    RunnerFileReference, TokenCursor, bind_opened_file, block_comment, mention_string_name,
    open_handle, open_mode_of_letters, quoted, runner_file_path, statement_end, tokens,
    tokens_with_interpolated_code, write_mode,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["//", "#"],
    block_comments: &[block_comment("/*", "*/")],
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

/// `<?=` opens PHP code that prints the value of its expression, like `<?php echo`.
///
/// - [PHP tags][tags]
///
/// [tags]: https://www.php.net/manual/en/language.basic-syntax.phptags.php
const SHORT_ECHO_TAG: &str = "<?=";

const CLOSING_TAG: &str = "?>";

/// PHP drops one line break, a line feed or a carriage return and a line feed, right after a
/// closing tag.
///
/// - [Instruction separation][separation]
///
/// [separation]: https://www.php.net/manual/en/language.basic-syntax.instruction-separation.php
const LINE_BREAKS_AFTER_A_CLOSING_TAG: [&str; 2] = ["\r\n", "\n"];

pub(crate) fn read(text: &str) -> ScriptReading {
    let mut reading = ScriptReading::default();
    let mut code = String::with_capacity(text.len());
    let mut short_echo_code: Vec<Range<usize>> = Vec::new();
    let mut position = 0;
    while position < text.len() {
        let rest = &text[position..];
        let opening = [OPENING_TAG, SHORT_ECHO_TAG]
            .into_iter()
            .filter_map(|tag| rest.find(tag).map(|offset| (offset, tag)))
            .min_by_key(|(offset, _)| *offset);
        let Some((opening, tag)) = opening else {
            print_template_text(&mut reading, rest, position);
            code.push_str(&" ".repeat(rest.len()));
            break;
        };
        print_template_text(&mut reading, &rest[..opening], position);
        code.push_str(&" ".repeat(opening + tag.len()));
        let code_start = position + opening + tag.len();
        let code_end = closing_tag_offset(text, code_start);
        if tag == SHORT_ECHO_TAG {
            short_echo_code.push(code_start..code_end);
        }
        code.push_str(&text[code_start..code_end]);
        position = code_end;
        if position < text.len() {
            code.push_str(&" ".repeat(CLOSING_TAG.len()));
            position += CLOSING_TAG.len();
            if let Some(line_break) = LINE_BREAKS_AFTER_A_CLOSING_TAG
                .into_iter()
                .find(|line_break| text[position..].starts_with(line_break))
            {
                code.push_str(&" ".repeat(line_break.len()));
                position += line_break.len();
            }
        }
    }
    let tokens = tokens(&code, &SYNTAX);
    let cursor = TokenCursor::new(&tokens);
    let code_tokens = tokens_with_interpolated_code(&code, &SYNTAX);
    let code_cursor = TokenCursor::new(&code_tokens);
    for index in 0..code_tokens.len() {
        read_environment_access(&code, &code_cursor, index, &mut reading);
    }
    let mut bindings = RunnerFileBindings::default();
    for index in 0..tokens.len() {
        if let Some(short_echo) = short_echo_code.iter().find(|short_echo| {
            short_echo.contains(&cursor.range(index).start)
                && (index == 0 || !short_echo.contains(&cursor.range(index - 1).start))
        }) {
            let end = statement_end(&cursor, index).min(
                (index..tokens.len())
                    .find(|later| cursor.range(*later).start >= short_echo.end)
                    .unwrap_or(tokens.len()),
            );
            print_arguments(&cursor, index, end, short_echo.clone(), &mut reading);
        }
        super::source_tokens::read_with_unmodelled_call_fallback(
            &cursor,
            index,
            &mut reading,
            &mut bindings,
            |reading, bindings| read_output(&cursor, index, reading, bindings),
        );
    }
    reading
        .standard_output
        .sort_by_key(|write| write.byte_range.start);
    super::source_tokens::writes_in_braced_blocks_are_unknown(&mut reading, &tokens, |_| false);
    super::source_tokens::writes_in_guarded_statements_are_unknown(
        &mut reading,
        &tokens,
        &[
            "if", "else", "elseif", "while", "for", "foreach", "do", "and",
        ],
    );
    reading
}

fn closing_tag_offset(text: &str, code_start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut index = code_start;
    while index < bytes.len() {
        match bytes[index] {
            quote @ (b'\'' | b'"') => {
                index += 1;
                while index < bytes.len() && bytes[index] != quote {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                index += 1;
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index = text[index + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |offset| index + 2 + offset + 2);
            }
            b'?' if bytes.get(index + 1) == Some(&b'>') => return index,
            _ => index += 1,
        }
    }
    bytes.len()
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
            Some(literal) if cursor.is_word(index, "putenv") => {
                let start = literal.content_range.start;
                let source_name_end = text[literal.content_range.clone()]
                    .find('=')
                    .map(|offset| start + offset);
                match (
                    literal
                        .value
                        .as_deref()
                        .and_then(|value| value.split_once('=')),
                    source_name_end,
                ) {
                    (Some((name, _)), Some(source_name_end)) => {
                        reading.mention(
                            name,
                            start..source_name_end,
                            EnvironmentVariableAccess::Set,
                        );
                        true
                    }
                    (Some(_) | None, _) => false,
                }
            }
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
            let mode = match arguments
                .get(1)
                .map(|mode| cursor.literal_value(mode.clone()))
            {
                Some(WrittenText::Literal(letters)) => open_mode_of_letters(&letters),
                Some(WrittenText::Unknown) => OpenMode::UnknownWrites,
                None => OpenMode::ReadOnly,
            };
            bind_opened_file(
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
        match runner_file_path(cursor, reading, bindings, index + 2..end) {
            Some(file) => bindings.bind(variable, RunnerFileReference::Path(file)),
            None => bindings.unbind(variable),
        }
        return;
    }
    if cursor.is_word(index, "file_put_contents")
        && let Some((arguments, _)) = cursor.arguments(index + 1)
        && let (Some(path), Some(content)) = (arguments.first(), arguments.get(1))
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        let (mode, text) = match arguments.get(2..) {
            Some([]) | None => (
                RunnerFileWriteMode::Truncate,
                cursor.literal_value(content.clone()),
            ),
            Some([flags]) => match file_put_contents_appends(cursor, flags.clone()) {
                Some(appends) => (write_mode(appends), cursor.literal_value(content.clone())),
                None => (RunnerFileWriteMode::Append, WrittenText::Unknown),
            },
            Some(_) => (RunnerFileWriteMode::Append, WrittenText::Unknown),
        };
        reading.write_runner_file(file, mode, text, cursor.source_range(path.clone()));
        return;
    }
    if (cursor.is_word(index, "fwrite") || cursor.is_word(index, "fputs"))
        && let Some((arguments, _)) = cursor.arguments(index + 1)
        && let (Some(handle), Some(content)) = (arguments.first(), arguments.get(1))
        && let Some(file) = open_handle(cursor, reading, bindings, handle.clone())
    {
        let text = if arguments.len() == 2 {
            cursor.literal_value(content.clone())
        } else {
            WrittenText::Unknown
        };
        reading.write_runner_file(
            file,
            RunnerFileWriteMode::Append,
            text,
            cursor.source_range(handle.clone()),
        );
        return;
    }
    if !(cursor.is_word(index, "echo") || cursor.is_word(index, "print")) {
        return;
    }
    print_arguments(
        cursor,
        index + 1,
        statement_end(cursor, index + 1),
        cursor.range(index),
        reading,
    );
}

fn print_arguments(
    cursor: &TokenCursor<'_>,
    first: usize,
    end: usize,
    statement_range: Range<usize>,
    reading: &mut ScriptReading,
) {
    let mut arguments = Vec::new();
    let mut start = first;
    for position in first..end {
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
        _ => statement_range,
    };
    reading.print(concatenated(cursor, &arguments), range);
}

/// The flags of `file_put_contents` that the reader models are `FILE_APPEND`, `LOCK_EX` and `0`,
/// joined with `|`. Returns whether they append, or nothing for other flags.
fn file_put_contents_appends(cursor: &TokenCursor<'_>, flags: Range<usize>) -> Option<bool> {
    let flags = cursor.significant_range(flags);
    let mut appends = false;
    for (position, index) in flags.enumerate() {
        let is_flag = position % 2 == 0;
        if is_flag {
            match cursor.word(index) {
                Some("FILE_APPEND") => appends = true,
                Some("LOCK_EX" | "0") => {}
                _ => return None,
            }
        } else if !cursor.is_punctuation(index, b'|') {
            return None;
        }
    }
    Some(appends)
}
