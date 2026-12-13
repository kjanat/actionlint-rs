use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, OpenMode, RunnerFileBindings,
    RunnerFileReference, Token, TokenCursor, TokenKind, append_marker, bind_opened_file,
    block_comment, mention_string_name, open_handle, open_mode_of_letters, quoted,
    runner_file_path, statement_end, tokens, tokens_with_interpolated_code,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["#"],
    block_comments: &[block_comment("=begin", "=end")],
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
    let mut block_handles: Vec<BlockHandle> = Vec::new();
    for index in 0..tokens.len() {
        block_handles.retain(|block_handle| {
            let open = index <= block_handle.block_end;
            if !open {
                bindings.unbind(&block_handle.handle);
            }
            open
        });
        super::source_tokens::read_with_unmodelled_call_fallback(
            &cursor,
            index,
            &mut reading,
            &mut bindings,
            |reading, bindings| read_output(&cursor, index, reading, bindings, &mut block_handles),
        );
    }
    super::source_tokens::writes_in_braced_blocks_are_unknown(&mut reading, &tokens, |header| {
        header
            .iter()
            .any(|token| matches!(&token.kind, TokenKind::Word(word) if word == "open"))
    });
    writes_in_keyword_blocks_are_unknown(&mut reading, &tokens);
    super::source_tokens::writes_in_guarded_statements_are_unknown(
        &mut reading,
        &tokens,
        &["if", "unless", "while", "until", "and"],
    );
    super::source_tokens::printed_text_is_unknown_with_output_separators(&mut reading, &tokens);
    reading
}

struct BlockHandle {
    handle: String,
    block_start: usize,
    block_end: usize,
}

const KEYWORDS_ENDED_BY_END: &[&str] = &["do", "def", "class", "module", "begin", "case"];

/// `if`, `unless`, `while` and `until` need an `end` only at the start of an expression, and a
/// modifier after a statement needs none.
const KEYWORDS_ENDED_BY_END_AT_THE_START_OF_AN_EXPRESSION: &[&str] =
    &["if", "unless", "while", "until"];

fn starts_an_expression(cursor: &TokenCursor<'_>, index: usize) -> bool {
    index == 0
        || cursor.is_line_break(index - 1)
        || cursor.is_punctuation(index - 1, b';')
        || cursor.is_punctuation(index - 1, b'(')
        || cursor.is_punctuation(index - 1, b'=')
}

fn block_end(cursor: &TokenCursor<'_>, block_start: usize) -> usize {
    let braced = cursor.is_punctuation(block_start, b'{');
    let mut depth = 0_usize;
    for index in block_start..cursor.tokens.len() {
        let opens = if braced {
            cursor.is_punctuation(index, b'{')
        } else {
            cursor.word(index).is_some_and(|word| {
                KEYWORDS_ENDED_BY_END.contains(&word)
                    || KEYWORDS_ENDED_BY_END_AT_THE_START_OF_AN_EXPRESSION.contains(&word)
                        && starts_an_expression(cursor, index)
            })
        };
        let closes = if braced {
            cursor.is_punctuation(index, b'}')
        } else {
            cursor.is_word(index, "end")
        };
        if opens {
            depth += 1;
        } else if closes {
            depth -= 1;
            if depth == 0 {
                return index;
            }
        }
    }
    cursor.tokens.len()
}

fn block_parameters_end(cursor: &TokenCursor<'_>, block_start: usize) -> Option<usize> {
    if !cursor.is_punctuation(block_start + 1, b'|') {
        return None;
    }
    (block_start + 2..cursor.tokens.len()).find(|index| cursor.is_punctuation(*index, b'|'))
}

fn keyword_argument_value<'cursor>(
    cursor: &TokenCursor<'cursor>,
    argument: &Range<usize>,
) -> Option<(&'cursor str, Range<usize>)> {
    let significant = cursor.significant_range(argument.clone());
    let keyword = cursor.word(significant.start)?;
    if !cursor.is_punctuation(significant.start + 1, b':') {
        return None;
    }
    Some((keyword, significant.start + 2..significant.end))
}

fn file_open_mode(cursor: &TokenCursor<'_>, arguments: &[Range<usize>]) -> OpenMode {
    let keyword_mode =
        arguments
            .iter()
            .find_map(|argument| match keyword_argument_value(cursor, argument) {
                Some(("mode", value)) => Some(value),
                _ => None,
            });
    let positional_mode = || {
        arguments
            .get(1)
            .filter(|argument| keyword_argument_value(cursor, argument).is_none())
            .cloned()
    };
    let Some(mode) = keyword_mode.or_else(positional_mode) else {
        return OpenMode::ReadOnly;
    };
    match cursor.literal_value(mode.clone()) {
        WrittenText::Literal(letters) => {
            let access_letters = letters.split(':').next().unwrap_or_default();
            open_mode_of_letters(access_letters)
        }
        WrittenText::Unknown if append_marker(cursor, mode) => {
            OpenMode::Write(RunnerFileWriteMode::Append)
        }
        WrittenText::Unknown => OpenMode::UnknownWrites,
    }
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
            let after_name = if cursor.is_punctuation(index + 3, b'?') {
                index + 4
            } else {
                index + 3
            };
            let mentioned = call_arguments(cursor, after_name)
                .first()
                .and_then(|first| cursor.literal_argument(first.clone()))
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
    block_handles: &mut Vec<BlockHandle>,
) {
    if cursor.sequence(index, &["File", ".", "open", "("])
        && let Some((arguments, block_start)) = cursor.arguments(index + 3)
        && let Some(path) = arguments.first()
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        if (cursor.is_punctuation(block_start, b'{') || cursor.is_word(block_start, "do"))
            && block_parameters_end(cursor, block_start).is_some()
            && let Some(handle) = cursor.word(block_start + 2)
        {
            bind_opened_file(
                reading,
                bindings,
                handle,
                file,
                file_open_mode(cursor, &arguments),
                cursor.range(index + 2),
            );
            block_handles.push(BlockHandle {
                handle: handle.to_owned(),
                block_start,
                block_end: block_end(cursor, block_start),
            });
        }
        return;
    }
    if (cursor.is_punctuation(index, b'{') || cursor.is_word(index, "do"))
        && !block_handles
            .iter()
            .any(|block_handle| block_handle.block_start == index)
        && let Some(parameters_end) = block_parameters_end(cursor, index)
    {
        for parameter in index + 2..parameters_end {
            if let Some(name) = cursor.word(parameter) {
                bindings.unbind(name);
            }
        }
        return;
    }
    if cursor.sequence(index, &["File", ".", "write", "("])
        && let Some((arguments, _)) = cursor.arguments(index + 3)
        && let (Some(path), Some(content)) = (arguments.first(), arguments.get(1))
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        let modes: Vec<Option<OpenMode>> = arguments
            .iter()
            .skip(2)
            .map(|argument| file_write_mode_option(cursor, argument.clone()))
            .collect();
        let (mode, text) = match modes.as_slice() {
            [] => (
                RunnerFileWriteMode::Truncate,
                cursor.literal_value(content.clone()),
            ),
            [Some(OpenMode::Write(mode))] => (*mode, cursor.literal_value(content.clone())),
            _ => (RunnerFileWriteMode::Append, WrittenText::Unknown),
        };
        reading.write_runner_file(file, mode, text, cursor.source_range(path.clone()));
        return;
    }
    if let Some(variable) = cursor.word(index)
        && cursor.is_punctuation(index + 1, b'=')
        && !cursor.is_punctuation(index + 2, b'=')
        && !cursor.is_punctuation(index.wrapping_sub(1), b'.')
    {
        let end = statement_end(cursor, index + 2);
        match runner_file_path(cursor, reading, bindings, index + 2..end) {
            Some(file) => bindings.bind(variable, RunnerFileReference::Path(file)),
            None => bindings.unbind(variable),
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

/// A Ruby `do ... end` block runs once when it is the block of `open`, and a `begin`, `class` or
/// `module` body runs once. A `def`, `if`, `unless`, `while`, `until`, `for` or `case` body and
/// any other `do` block may run any number of times.
fn writes_in_keyword_blocks_are_unknown(reading: &mut ScriptReading, tokens: &[Token]) {
    let starts_a_statement = |index: usize| {
        index == 0
            || matches!(
                tokens[index - 1].kind,
                TokenKind::LineBreak | TokenKind::Punctuation(b';' | b'=')
            )
    };
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut conditional_blocks: Vec<Range<usize>> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let TokenKind::Word(word) = &token.kind else {
            continue;
        };
        match word.as_str() {
            "do" => {
                let statement_start = tokens[..index]
                    .iter()
                    .rposition(|token| {
                        matches!(
                            token.kind,
                            TokenKind::LineBreak | TokenKind::Punctuation(b';')
                        )
                    })
                    .map_or(0, |boundary| boundary + 1);
                let opens_a_file = tokens[statement_start..index]
                    .iter()
                    .any(|token| matches!(&token.kind, TokenKind::Word(word) if word == "open"));
                open.push((token.range.start, opens_a_file));
            }
            "begin" | "class" | "module" if starts_a_statement(index) => {
                open.push((token.range.start, true));
            }
            "def" | "if" | "unless" | "while" | "until" | "for" | "case"
                if starts_a_statement(index) =>
            {
                open.push((token.range.start, false));
            }
            "end" => {
                if let Some((start, runs_once)) = open.pop()
                    && !runs_once
                {
                    conditional_blocks.push(start..token.range.end);
                }
            }
            _ => {}
        }
    }
    conditional_blocks.extend(
        open.into_iter()
            .filter(|(_, runs_once)| !runs_once)
            .map(|(start, _)| start..usize::MAX),
    );
    for write in &mut reading.runner_file_writes {
        if conditional_blocks
            .iter()
            .any(|block| block.contains(&write.destination_byte_range.start))
        {
            write.text = WrittenText::Unknown;
        }
    }
    super::source_tokens::writes_through_conditional_bindings_are_unknown(
        reading,
        tokens,
        &conditional_blocks,
    );
}

/// `File.write` takes its mode as `mode: 'a'`. An offset or another option makes the written text
/// unknown.
fn file_write_mode_option(cursor: &TokenCursor<'_>, argument: Range<usize>) -> Option<OpenMode> {
    let argument = cursor.significant_range(argument);
    if argument.len() != 3
        || !cursor.is_word(argument.start, "mode")
        || !cursor.is_punctuation(argument.start + 1, b':')
    {
        return None;
    }
    let WrittenText::Literal(letters) = cursor.literal_value(argument.start + 2..argument.end)
    else {
        return None;
    };
    Some(open_mode_of_letters(&letters))
}
