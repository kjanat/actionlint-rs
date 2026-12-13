use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, OpenMode, RunnerFileBindings,
    RunnerFileReference, TokenCursor, bind_opened_file, block_comment, mention_string_name,
    open_handle, quoted, runner_file_path, statement_end, tokens, tokens_with_interpolated_code,
    with_newline,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["//"],
    block_comments: &[block_comment("/*", "*/").nesting()],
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
    let imports = std_env_imports(&code_cursor, code_tokens.len());
    for index in 0..code_tokens.len() {
        read_environment_access(text, &code_cursor, &imports, index, &mut reading);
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
        super::source_tokens::header_declares(header, "fn", "main")
    });
    super::source_tokens::writes_in_guarded_statements_are_unknown(&mut reading, &tokens, &[]);
    reading
}

#[derive(Default)]
struct StdEnvImports {
    module_aliases: Vec<String>,
    functions: Vec<(String, String)>,
}

impl StdEnvImports {
    fn function(&self, local_name: &str) -> Option<&str> {
        self.functions
            .iter()
            .rev()
            .find(|(name, _)| name == local_name)
            .map(|(_, function)| function.as_str())
    }
}

fn std_env_imports(cursor: &TokenCursor<'_>, length: usize) -> StdEnvImports {
    let mut imports = StdEnvImports::default();
    for index in 0..length {
        if !cursor.sequence(index, &["use", "std", ":", ":", "env"]) {
            continue;
        }
        let after_module = index + 5;
        if cursor.is_word(after_module, "as")
            && let Some(alias) = cursor.word(after_module + 1)
        {
            imports.module_aliases.push(alias.to_owned());
            continue;
        }
        if !cursor.sequence(after_module, &[":", ":"]) {
            continue;
        }
        let items_start = after_module + 2;
        if cursor.is_punctuation(items_start, b'{') {
            let mut position = items_start + 1;
            while let Some(next) = imported_function(cursor, &mut imports, position) {
                position = next;
                if !cursor.is_punctuation(position, b',') {
                    break;
                }
                position += 1;
                while cursor.is_line_break(position) {
                    position += 1;
                }
            }
        } else {
            imported_function(cursor, &mut imports, items_start);
        }
    }
    imports
}

fn imported_function(
    cursor: &TokenCursor<'_>,
    imports: &mut StdEnvImports,
    position: usize,
) -> Option<usize> {
    let position = (position..cursor.tokens.len()).find(|index| !cursor.is_line_break(*index))?;
    let function = cursor.word(position)?;
    let (local_name, after) = if cursor.is_word(position + 1, "as") {
        (cursor.word(position + 2)?, position + 3)
    } else {
        (function, position + 1)
    };
    imports
        .functions
        .push((local_name.to_owned(), function.to_owned()));
    Some(after)
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    imports: &StdEnvImports,
    index: usize,
    reading: &mut ScriptReading,
) {
    let module = cursor
        .word(index)
        .filter(|word| *word == "env" || imports.module_aliases.iter().any(|alias| alias == word));
    let follows_a_path_or_field = cursor.is_punctuation(index.wrapping_sub(1), b':')
        || cursor.is_punctuation(index.wrapping_sub(1), b'.');
    let call = if module.is_some()
        && cursor.sequence(index + 1, &[":", ":"])
        && cursor.is_punctuation(index + 4, b'(')
    {
        cursor.word(index + 3).map(|function| (function, index + 4))
    } else if !follows_a_path_or_field
        && cursor.is_punctuation(index + 1, b'(')
        && let Some(function) = cursor.word(index).and_then(|word| imports.function(word))
    {
        Some((function, index + 1))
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

fn contains_sequence(cursor: &TokenCursor<'_>, range: Range<usize>, sequence: &[&str]) -> bool {
    range
        .into_iter()
        .any(|index| cursor.sequence(index, sequence))
}

/// `File::open` reads, `File::create` truncates, and `OpenOptions` writes over the start of the
/// file with `write(true)` alone.
fn opened_path(cursor: &TokenCursor<'_>, value: Range<usize>) -> Option<Range<usize>> {
    let call = value.clone().find(|index| {
        (cursor.is_word(*index, "open") || cursor.is_word(*index, "create"))
            && cursor.is_punctuation(index + 1, b'(')
    })?;
    let (arguments, _) = cursor.arguments(call + 1)?;
    arguments.into_iter().next()
}

fn open_mode(cursor: &TokenCursor<'_>, value: Range<usize>) -> Option<OpenMode> {
    if contains_sequence(cursor, value.clone(), &["File", ":", ":", "create"]) {
        return Some(OpenMode::Write(RunnerFileWriteMode::Truncate));
    }
    if contains_sequence(cursor, value.clone(), &["File", ":", ":", "open"]) {
        return Some(OpenMode::ReadOnly);
    }
    let options = cursor.contains_word(value.clone(), "OpenOptions")
        || contains_sequence(cursor, value.clone(), &["File", ":", ":", "options"]);
    if !options {
        return None;
    }
    let option_set =
        |option: &str| contains_sequence(cursor, value.clone(), &[option, "(", "true"]);
    Some(if option_set("append") {
        OpenMode::Write(RunnerFileWriteMode::Append)
    } else if option_set("truncate") {
        OpenMode::Write(RunnerFileWriteMode::Truncate)
    } else if option_set("write") {
        OpenMode::UnknownWrites
    } else {
        OpenMode::ReadOnly
    })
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
        let path = opened_path(cursor, value.clone()).unwrap_or_else(|| value.clone());
        let Some(file) = runner_file_path(cursor, reading, bindings, path) else {
            bindings.unbind(variable);
            return;
        };
        match open_mode(cursor, value) {
            Some(mode) => bind_opened_file(
                reading,
                bindings,
                variable,
                file,
                mode,
                cursor.range(value_start),
            ),
            None => bindings.bind(variable, RunnerFileReference::Path(file)),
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
