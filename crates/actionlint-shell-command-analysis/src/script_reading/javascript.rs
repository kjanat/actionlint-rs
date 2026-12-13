use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, TokenCursor,
    block_comment, joined_literals, mention_string_name, quoted, runner_file_path,
    runner_file_reference, statement_end, tokens, tokens_with_interpolated_code, with_newline,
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
    let code = without_regular_expressions(text);
    let tokens = tokens(&code, &SYNTAX);
    let cursor = TokenCursor::new(&tokens);
    let mut reading = ScriptReading::default();
    let code_tokens = tokens_with_interpolated_code(&code, &SYNTAX);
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
        &["if", "else", "while", "for", "do"],
    );
    reading
}

const WORDS_BEFORE_AN_EXPRESSION: [&str; 13] = [
    "return",
    "typeof",
    "case",
    "do",
    "else",
    "in",
    "of",
    "void",
    "yield",
    "await",
    "delete",
    "new",
    "instanceof",
];

/// A `/` starts a regular expression literal where an expression can start, and divides after an
/// operand.
///
/// - [ECMAScript, Lexical grammar, Goal symbols][goal-symbols]
///
/// [goal-symbols]: https://tc39.es/ecma262/#sec-ecmascript-language-lexical-grammar
fn without_regular_expressions(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut code = bytes.to_vec();
    let mut index = 0;
    let mut last_significant: Option<usize> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        let rest = &bytes[index..];
        if rest.starts_with(b"//") {
            index += rest
                .iter()
                .position(|byte| *byte == b'\n')
                .unwrap_or(rest.len());
            continue;
        }
        if let Some(comment) = rest.strip_prefix(b"/*") {
            index += comment
                .windows(2)
                .position(|pair| pair == b"*/")
                .map_or(rest.len(), |end| end + 4);
            continue;
        }
        if matches!(byte, b'\'' | b'"' | b'`') {
            index += 1;
            while index < bytes.len() && bytes[index] != byte {
                index += if bytes[index] == b'\\' { 2 } else { 1 };
            }
            last_significant = Some(index.min(bytes.len().saturating_sub(1)));
            index += 1;
            continue;
        }
        if byte == b'/' && starts_an_expression(text, last_significant) {
            let start = index;
            index += 1;
            let mut in_class = false;
            while index < bytes.len() && bytes[index] != b'\n' {
                match bytes[index] {
                    b'\\' => index += 1,
                    b'[' => in_class = true,
                    b']' => in_class = false,
                    b'/' if !in_class => break,
                    _ => {}
                }
                index += 1;
            }
            index = (index + 1).min(bytes.len());
            while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
                index += 1;
            }
            for blanked in &mut code[start..index] {
                if *blanked != b'\n' {
                    *blanked = b' ';
                }
            }
            last_significant = Some(index - 1);
            continue;
        }
        if !byte.is_ascii_whitespace() {
            last_significant = Some(index);
        }
        index += 1;
    }
    String::from_utf8(code).unwrap_or_else(|_| text.to_owned())
}

fn starts_an_expression(text: &str, last_significant: Option<usize>) -> bool {
    let Some(last) = last_significant else {
        return true;
    };
    let bytes = text.as_bytes();
    let byte = bytes[last];
    if matches!(byte, b')' | b']' | b'}' | b'\'' | b'"' | b'`') {
        return false;
    }
    if !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')) {
        return true;
    }
    let word_start = bytes[..=last]
        .iter()
        .rposition(|byte| !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')))
        .map_or(0, |position| position + 1);
    WORDS_BEFORE_AN_EXPRESSION.contains(&&text[word_start..=last])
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
            let names_its_binding = !cursor.is_punctuation(property.start + 1, b':');
            reading.mention(
                name,
                cursor.range(property.start),
                if names_its_binding {
                    EnvironmentVariableAccess::OtherForm
                } else {
                    EnvironmentVariableAccess::Read
                },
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
    let declared = matches!(cursor.word(index), Some("const" | "let" | "var"));
    let variable_index = if declared { index + 1 } else { index };
    if let Some(variable) = cursor.word(variable_index)
        && (declared || !cursor.is_punctuation(index.wrapping_sub(1), b'.'))
        && cursor.is_punctuation(variable_index + 1, b'=')
        && !cursor.is_punctuation(variable_index + 2, b'=')
    {
        let value = variable_index + 2..statement_end(cursor, variable_index + 2);
        match runner_file_reference(cursor, reading, bindings, value) {
            Some(reference) => bindings.bind(variable, reference),
            None => bindings.unbind(variable),
        }
        return;
    }
    // Node formats `%s`, `%d` and the other placeholders of a first string argument with the
    // arguments after it.
    // https://nodejs.org/api/util.html#utilformatformat-args
    if cursor.sequence(index, &["console", "."])
        && !cursor.is_punctuation(index.wrapping_sub(1), b'.')
        && matches!(cursor.word(index + 2), Some("log" | "info" | "debug"))
        && let Some((arguments, _)) = cursor.arguments(index + 3)
    {
        let range = arguments_range(cursor, &arguments).unwrap_or_else(|| cursor.range(index));
        let formats_its_arguments = arguments.len() > 1
            && !matches!(
                arguments.first().map(|first| cursor.literal_value(first.clone())),
                Some(WrittenText::Literal(format)) if !format.contains('%')
            );
        if formats_its_arguments {
            reading.print(WrittenText::Unknown, range);
            return;
        }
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
        Some("writeFileSync" | "writeFile" | "writeTextFileSync" | "writeTextFile") => {
            FileWriteCall::TruncatesUnlessAskedToAppend
        }
        Some("write")
            if cursor.is_word(index.wrapping_sub(2), "Bun")
                && cursor.is_punctuation(index.wrapping_sub(1), b'.') =>
        {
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
    let options = arguments
        .get(2..)
        .unwrap_or_default()
        .iter()
        .map(|argument| file_write_option(cursor, argument.clone()))
        .collect::<Option<Vec<FileWriteOption>>>();
    let Some(options) = options else {
        reading.write_runner_file(
            file,
            RunnerFileWriteMode::Append,
            WrittenText::Unknown,
            cursor.source_range(path.clone()),
        );
        return;
    };
    let asked_to_append = options.iter().find_map(|option| match option {
        FileWriteOption::Appends(appends) => Some(*appends),
        FileWriteOption::LeavesTheTextAsWritten => None,
    });
    let mode = match (asked_to_append, call) {
        (Some(true), _) | (None, FileWriteCall::Appends) => RunnerFileWriteMode::Append,
        (Some(false), _) | (None, FileWriteCall::TruncatesUnlessAskedToAppend) => {
            RunnerFileWriteMode::Truncate
        }
    };
    reading.write_runner_file(
        file,
        mode,
        cursor.literal_value(content.clone()),
        cursor.source_range(path.clone()),
    );
}

enum FileWriteOption {
    Appends(bool),
    LeavesTheTextAsWritten,
}

/// The options of a Node.js, Deno or Bun file write that the reader models: an encoding of
/// UTF-8, a callback, and an object of `flag`, `encoding`, `mode`, `append` and `create`.
fn file_write_option(cursor: &TokenCursor<'_>, argument: Range<usize>) -> Option<FileWriteOption> {
    let argument = cursor.significant_range(argument);
    if let Some(literal) = cursor.literal_argument(argument.clone()) {
        return is_utf8(literal.value.as_deref())
            .then_some(FileWriteOption::LeavesTheTextAsWritten);
    }
    let is_callback = cursor.is_word(argument.start, "function")
        || argument.clone().any(|index| {
            cursor.is_punctuation(index, b'=') && cursor.is_punctuation(index + 1, b'>')
        });
    if is_callback {
        return Some(FileWriteOption::LeavesTheTextAsWritten);
    }
    let (properties, after) = cursor.arguments(argument.start)?;
    if !cursor.is_punctuation(argument.start, b'{') || after != argument.end {
        return None;
    }
    let mut appends = None;
    for property in properties {
        let property = cursor.significant_range(property);
        if property.len() < 3 || !cursor.is_punctuation(property.start + 1, b':') {
            return None;
        }
        let value = property.start + 2..property.end;
        let literal = cursor
            .literal_argument(value.clone())
            .and_then(|literal| literal.value.as_deref());
        match cursor.word(property.start)? {
            "flag" => match literal? {
                "a" | "a+" | "as" | "as+" => appends = Some(true),
                "w" | "w+" => appends = Some(false),
                _ => return None,
            },
            "append" => match cursor.word(value.start).filter(|_| value.len() == 1)? {
                "true" => appends = Some(true),
                "false" => appends = Some(false),
                _ => return None,
            },
            "encoding" if is_utf8(literal) => {}
            "mode" | "create" if value.len() == 1 => {}
            _ => return None,
        }
    }
    Some(appends.map_or(
        FileWriteOption::LeavesTheTextAsWritten,
        FileWriteOption::Appends,
    ))
}

fn is_utf8(encoding: Option<&str>) -> bool {
    encoding
        .is_some_and(|encoding| matches!(encoding.to_ascii_lowercase().as_str(), "utf8" | "utf-8"))
}

fn arguments_range(cursor: &TokenCursor<'_>, arguments: &[Range<usize>]) -> Option<Range<usize>> {
    let first = arguments.first()?;
    let last = arguments.last()?;
    Some(cursor.source_range(first.clone()).start..cursor.source_range(last.clone()).end)
}
