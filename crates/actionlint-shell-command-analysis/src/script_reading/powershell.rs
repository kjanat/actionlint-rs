use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, RunnerFileBindings, RunnerFileReference,
    TokenCursor, block_comment, mention_string_name, quoted, runner_file_path, tokens,
    tokens_with_interpolated_code, write_mode,
};
use super::{
    EnvironmentVariableAccess, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm,
    WrittenText,
};

const SYNTAX: LanguageSyntax = LanguageSyntax {
    line_comments: &["#"],
    block_comments: &[block_comment("<#", "#>")],
    strings: &[
        quoted(
            "@",
            "'\n",
            "\n'@",
            EscapeStyle::Raw,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "@",
            "\"\n",
            "\n\"@",
            EscapeStyle::Backtick,
            InterpolationStyle::DollarNameOrParenthesis,
        ),
        quoted(
            "",
            "'",
            "'",
            EscapeStyle::DoubledQuote,
            InterpolationStyle::NoInterpolation,
        ),
        quoted(
            "",
            "\"",
            "\"",
            EscapeStyle::Backtick,
            InterpolationStyle::DollarNameOrParenthesis,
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
    let mut start = 0;
    for index in 0..=tokens.len() {
        if index == tokens.len()
            || cursor.is_line_break(index)
            || cursor.is_punctuation(index, b';')
        {
            if start < index {
                read_statement(&cursor, start..index, &mut reading, &mut bindings);
                for call in start..index {
                    super::source_tokens::write_through_unmodelled_call(
                        &cursor,
                        call,
                        &mut reading,
                        &bindings,
                    );
                }
            }
            start = index + 1;
        }
    }
    super::source_tokens::writes_in_braced_blocks_are_unknown(&mut reading, &tokens, |_| false);
    super::source_tokens::writes_in_guarded_statements_are_unknown(&mut reading, &tokens, &[]);
    reading
}

fn assigned_at(cursor: &TokenCursor<'_>, index: usize) -> bool {
    cursor.is_punctuation(index, b'=') && !cursor.is_punctuation(index + 1, b'=')
}

fn command_name(cursor: &TokenCursor<'_>, index: usize) -> Option<String> {
    let first = cursor.word(index)?;
    if cursor.is_punctuation(index + 1, b'-')
        && let Some(second) = cursor.word(index + 2)
        && cursor.range(index).end == cursor.range(index + 1).start
        && cursor.range(index + 1).end == cursor.range(index + 2).start
    {
        return Some(format!("{first}-{second}").to_ascii_lowercase());
    }
    Some(first.to_ascii_lowercase())
}

/// The item commands of PowerShell and their aliases, which take a provider path such as
/// `Env:HEAD_REF` positionally or through `-Path` or `-LiteralPath`.
///
/// - [about_Environment_Provider][provider]
///
/// [provider]: https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_environment_provider
const PROVIDER_ITEM_COMMANDS: [&str; 23] = [
    "get-childitem",
    "gci",
    "dir",
    "ls",
    "get-item",
    "gi",
    "get-content",
    "gc",
    "cat",
    "type",
    "test-path",
    "set-item",
    "si",
    "new-item",
    "ni",
    "remove-item",
    "ri",
    "rm",
    "del",
    "clear-item",
    "cli",
    "rename-item",
    "copy-item",
];

fn command_name_length(cursor: &TokenCursor<'_>, index: usize) -> usize {
    match command_name(cursor, index) {
        Some(name) if name.contains('-') => 3,
        Some(_) => 1,
        None => 0,
    }
}

/// A command starts a statement, a pipeline element, a block, a subexpression or the value of
/// an assignment, or follows the call operator `&`.
fn at_command_position(cursor: &TokenCursor<'_>, index: usize) -> bool {
    let Some(previous) = index.checked_sub(1) else {
        return true;
    };
    let inside_an_interpolation = cursor.text(previous).is_some() && {
        let string = cursor.range(previous);
        let token = cursor.range(index);
        string.start <= token.start && token.end <= string.end
    };
    inside_an_interpolation
        || cursor.is_line_break(previous)
        || b";|{(&="
            .iter()
            .any(|byte| cursor.is_punctuation(previous, *byte))
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
) {
    let command = if at_command_position(cursor, index) {
        command_name(cursor, index)
    } else {
        None
    };
    if matches!(command.as_deref(), Some("invoke-expression" | "iex")) {
        reading.unlisted(
            UnlistedEnvironmentReadForm::EvaluatedCode,
            cursor.range(index),
        );
        return;
    }
    if command
        .as_deref()
        .is_some_and(|command| PROVIDER_ITEM_COMMANDS.contains(&command))
    {
        let after = index + command_name_length(cursor, index);
        let provider_path = (after..)
            .take_while(|argument| {
                *argument < cursor.tokens.len()
                    && !cursor.is_line_break(*argument)
                    && !cursor.is_punctuation(*argument, b';')
                    && !cursor.is_punctuation(*argument, b'|')
            })
            .find(|argument| {
                cursor.is_word_ignoring_case(*argument, "env")
                    && cursor.is_punctuation(argument + 1, b':')
                    && !cursor.is_punctuation(argument.wrapping_sub(1), b'{')
            });
        if let Some(provider_path) = provider_path {
            reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                cursor.range(index).start..cursor.range(provider_path + 1).end,
            );
        }
        return;
    }
    if cursor.is_word_ignoring_case(index, "$env") && cursor.is_punctuation(index + 1, b':') {
        match cursor.word(index + 2) {
            Some(name) if cursor.range(index + 1).end == cursor.range(index + 2).start => {
                let access = if assigned_at(cursor, index + 3) {
                    EnvironmentVariableAccess::Set
                } else {
                    EnvironmentVariableAccess::Read
                };
                reading.mention(name, cursor.range(index + 2), access);
            }
            _ => reading.unlisted(
                UnlistedEnvironmentReadForm::ComputedName,
                cursor.range(index).start..cursor.range(index + 1).end,
            ),
        }
        return;
    }
    if cursor.is_punctuation(index, b'$')
        && cursor.is_punctuation(index + 1, b'{')
        && cursor.is_word_ignoring_case(index + 2, "env")
        && cursor.is_punctuation(index + 3, b':')
        && let Some(name) = cursor.word(index + 4)
        && cursor.is_punctuation(index + 5, b'}')
    {
        let access = if assigned_at(cursor, index + 6) {
            EnvironmentVariableAccess::Set
        } else {
            EnvironmentVariableAccess::Read
        };
        reading.mention(name, cursor.range(index + 4), access);
        return;
    }
    if cursor.is_word_ignoring_case(index, "Environment")
        && cursor.is_punctuation(index + 1, b']')
        && cursor.sequence(index + 2, &[":", ":"])
        && cursor.is_punctuation(index + 5, b'(')
    {
        let Some(method) = cursor.word(index + 4) else {
            return;
        };
        let access = if method.eq_ignore_ascii_case("GetEnvironmentVariable") {
            EnvironmentVariableAccess::Read
        } else if method.eq_ignore_ascii_case("SetEnvironmentVariable") {
            EnvironmentVariableAccess::Set
        } else if method.eq_ignore_ascii_case("GetEnvironmentVariables")
            || method.eq_ignore_ascii_case("ExpandEnvironmentVariables")
        {
            reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                cursor.range(index).start..cursor.range(index + 4).end,
            );
            return;
        } else {
            return;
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
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputCommand {
    WriteOutput,
    WriteHost,
    BareValue,
}

fn redirection(
    cursor: &TokenCursor<'_>,
    range: &Range<usize>,
) -> Option<(usize, RunnerFileWriteMode)> {
    for index in range.clone() {
        if !cursor.is_punctuation(index, b'>') {
            continue;
        }
        if cursor.range(index).start > 0
            && cursor
                .word(index.wrapping_sub(1))
                .is_some_and(|word| word.bytes().all(|byte| byte.is_ascii_digit()))
            && cursor.range(index - 1).end == cursor.range(index).start
        {
            return None;
        }
        return Some(if cursor.is_punctuation(index + 1, b'>') {
            (index, RunnerFileWriteMode::Append)
        } else {
            (index, RunnerFileWriteMode::Truncate)
        });
    }
    None
}

const WRITE_OUTPUT_SWITCHES: &[&str] = &["NoEnumerate"];
const WRITE_HOST_SWITCHES: &[&str] = &["NoNewline"];
const OUT_FILE_SWITCHES: &[&str] = &[
    "Append",
    "Force",
    "NoClobber",
    "NoNewline",
    "WhatIf",
    "Confirm",
];
const CONTENT_SWITCHES: &[&str] = &[
    "NoNewline",
    "Force",
    "PassThru",
    "WhatIf",
    "Confirm",
    "AsByteStream",
    "UseTransaction",
];

/// The parameters of `Out-File` whose effect on the written text the reader models.
const OUT_FILE_MODELLED_PARAMETERS: &[&str] = &[
    "FilePath",
    "Path",
    "LiteralPath",
    "Append",
    "Force",
    "NoClobber",
    "NoNewline",
    "WhatIf",
    "Confirm",
];
/// The parameters of `Add-Content` and `Set-Content` whose effect on the written text the reader
/// models.
const CONTENT_MODELLED_PARAMETERS: &[&str] = &[
    "Path",
    "LiteralPath",
    "Value",
    "NoNewline",
    "Force",
    "PassThru",
    "WhatIf",
    "Confirm",
];

/// The arguments of a command, after PowerShell binds each named parameter to the value after it
/// and leaves the other values to the positional parameters in order.
struct CommandArguments<'cursor> {
    named: Vec<(&'cursor str, Range<usize>)>,
    positional: Vec<Range<usize>>,
}

impl CommandArguments<'_> {
    fn named(&self, names: &[&str]) -> Option<Range<usize>> {
        self.named
            .iter()
            .find(|(name, _)| names.iter().any(|wanted| name.eq_ignore_ascii_case(wanted)))
            .map(|(_, value)| value.clone())
    }

    /// Whether every named parameter is one that the reader models for the command.
    fn names_only(&self, modelled: &[&str]) -> bool {
        self.named.iter().all(|(name, _)| {
            modelled
                .iter()
                .any(|modelled| name.eq_ignore_ascii_case(modelled))
        })
    }

    fn has_switch(&self, switch: &str) -> bool {
        self.named
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(switch))
    }

    fn bound<const N: usize>(&self, positions: [&[&str]; N]) -> [Option<Range<usize>>; N] {
        let mut unnamed = self.positional.iter();
        positions.map(|names| self.named(names).or_else(|| unnamed.next().cloned()))
    }
}

/// An argument runs over tokens without space between them, and a comma joins the values around
/// it into one array argument.
fn argument_end(cursor: &TokenCursor<'_>, start: usize, end: usize) -> usize {
    let mut index = start + 1;
    while index < end && !cursor.is_line_break(index) {
        let adjacent = cursor.range(index - 1).end == cursor.range(index).start;
        let joined = cursor.is_punctuation(index, b',') || cursor.is_punctuation(index - 1, b',');
        if !(adjacent || joined) {
            break;
        }
        index += 1;
    }
    index
}

fn command_arguments<'cursor>(
    cursor: &TokenCursor<'cursor>,
    range: Range<usize>,
    switches: &[&str],
) -> CommandArguments<'cursor> {
    let mut arguments = CommandArguments {
        named: Vec::new(),
        positional: Vec::new(),
    };
    let mut index = range.start;
    while index < range.end {
        if cursor.is_punctuation(index, b'-')
            && let Some(name) = cursor.word(index + 1)
        {
            let colon = cursor.is_punctuation(index + 2, b':');
            let is_switch = !colon
                && switches
                    .iter()
                    .any(|switch| name.eq_ignore_ascii_case(switch));
            let value_start = if colon { index + 3 } else { index + 2 };
            if is_switch || value_start >= range.end {
                arguments.named.push((name, value_start..value_start));
                index += 2;
                continue;
            }
            let value_end = argument_end(cursor, value_start, range.end);
            arguments.named.push((name, value_start..value_end));
            index = value_end;
            continue;
        }
        let value_end = argument_end(cursor, index, range.end);
        arguments.positional.push(index..value_end);
        index = value_end;
    }
    arguments
}

fn values_of(cursor: &TokenCursor<'_>, arguments: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut values = Vec::new();
    for argument in arguments {
        let mut start = argument.start;
        for index in argument.clone() {
            if cursor.is_punctuation(index, b',') {
                values.push(start..index);
                start = index + 1;
            }
        }
        values.push(start..argument.end);
    }
    values.retain(|value| !value.is_empty());
    values
}

fn literal_values(cursor: &TokenCursor<'_>, values: &[Range<usize>]) -> Vec<WrittenText> {
    values
        .iter()
        .map(|value| match (value.len(), value.start) {
            (1, index) => literal_token(cursor, index),
            _ => WrittenText::Unknown,
        })
        .collect()
}

fn literal_token(cursor: &TokenCursor<'_>, index: usize) -> WrittenText {
    match cursor.text(index) {
        Some(literal) => literal
            .value
            .clone()
            .map_or(WrittenText::Unknown, WrittenText::Literal),
        None => match cursor.word(index) {
            Some(word) if !word.starts_with('$') => WrittenText::Literal(word.to_owned()),
            _ => WrittenText::Unknown,
        },
    }
}

fn lines_of(values: Vec<WrittenText>, separator: Option<&str>, newline: bool) -> WrittenText {
    let mut text = String::new();
    for (position, value) in values.into_iter().enumerate() {
        let WrittenText::Literal(value) = value else {
            return WrittenText::Unknown;
        };
        match separator {
            Some(separator) if position > 0 => text.push_str(separator),
            Some(_) => {}
            None => {
                if position > 0 {
                    text.push('\n');
                }
            }
        }
        text.push_str(&value);
    }
    if newline {
        text.push('\n');
    }
    WrittenText::Literal(text)
}

fn read_statement(
    cursor: &TokenCursor<'_>,
    statement: Range<usize>,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
) {
    let start = statement.start;
    if let Some(variable) = cursor.word(start).filter(|word| word.starts_with('$'))
        && cursor.is_punctuation(start + 1, b'=')
        && !cursor.is_punctuation(start + 2, b'=')
    {
        match runner_file_path(cursor, reading, bindings, start + 2..statement.end) {
            Some(file) => bindings.bind(variable, RunnerFileReference::Path(file)),
            None => bindings.unbind(variable),
        }
        return;
    }
    let pipe = (statement.clone()).find(|index| cursor.is_punctuation(*index, b'|'));
    let producer = start..pipe.unwrap_or(statement.end);
    let name = command_name(cursor, start);
    let command = match name.as_deref() {
        Some("write-output" | "echo" | "write") => Some(OutputCommand::WriteOutput),
        Some("write-host") => Some(OutputCommand::WriteHost),
        Some("add-content" | "set-content" | "ac" | "sc") => {
            write_content_command(cursor, &producer, reading, bindings, name.as_deref());
            return;
        }
        _ if cursor.text(start).is_some() => Some(OutputCommand::BareValue),
        _ => None,
    };
    let Some(command) = command else {
        write_unknown_text_from_an_unmodelled_command(
            cursor, &statement, &producer, pipe, reading, bindings,
        );
        return;
    };
    let arguments_start = match command {
        OutputCommand::BareValue => start,
        OutputCommand::WriteOutput | OutputCommand::WriteHost => {
            start + command_name_length(cursor, start)
        }
    };
    let redirected = redirection(cursor, &producer);
    let arguments_end = redirected.map_or(producer.end, |(index, _)| index);
    let switches = match command {
        OutputCommand::WriteHost => WRITE_HOST_SWITCHES,
        OutputCommand::WriteOutput | OutputCommand::BareValue => WRITE_OUTPUT_SWITCHES,
    };
    let arguments = command_arguments(cursor, arguments_start..arguments_end, switches);
    let value_arguments: Vec<Range<usize>> = match command {
        OutputCommand::WriteOutput => arguments.named(&["InputObject"]).into_iter().collect(),
        OutputCommand::WriteHost => arguments.named(&["Object"]).into_iter().collect(),
        OutputCommand::BareValue => Vec::new(),
    }
    .into_iter()
    .chain(arguments.positional.iter().cloned())
    .collect();
    let modelled_names: &[&str] = match command {
        OutputCommand::WriteOutput => &["InputObject", "NoEnumerate"],
        OutputCommand::WriteHost => &["Object", "Separator", "NoNewline"],
        OutputCommand::BareValue => &[],
    };
    let values = if arguments.names_only(modelled_names) {
        literal_values(cursor, &values_of(cursor, &value_arguments))
    } else {
        vec![WrittenText::Unknown]
    };
    let value_range = match (value_arguments.first(), value_arguments.last()) {
        (Some(first), Some(last)) => cursor.source_range(first.start..last.end),
        _ => cursor.range(start),
    };
    if command == OutputCommand::WriteHost {
        let separator = match arguments.named(&["Separator"]) {
            Some(separator) => literal_values(cursor, &values_of(cursor, &[separator]))
                .into_iter()
                .next()
                .unwrap_or(WrittenText::Unknown),
            None => WrittenText::Literal(" ".to_owned()),
        };
        let text = match separator {
            WrittenText::Literal(separator) => {
                lines_of(values, Some(&separator), !arguments.has_switch("NoNewline"))
            }
            WrittenText::Unknown => WrittenText::Unknown,
        };
        reading.print(text, value_range);
        return;
    }
    if let Some((operator, mode)) = redirected {
        let target_start = match mode {
            RunnerFileWriteMode::Append => operator + 2,
            RunnerFileWriteMode::Truncate => operator + 1,
        };
        if let Some(file) = runner_file_path(cursor, reading, bindings, target_start..producer.end)
        {
            reading.write_runner_file(
                file,
                mode,
                lines_of(values, None, true),
                cursor.source_range(target_start..producer.end),
            );
        }
        return;
    }
    let Some(pipe) = pipe else {
        reading.print(lines_of(values, None, true), value_range);
        return;
    };
    write_piped_values(cursor, pipe + 1..statement.end, values, reading, bindings);
}

/// A file command at the end of a pipeline writes the values that the pipeline hands it.
fn write_piped_values(
    cursor: &TokenCursor<'_>,
    consumer: Range<usize>,
    values: Vec<WrittenText>,
    reading: &mut ScriptReading,
    bindings: &RunnerFileBindings,
) {
    let consumer_name = command_name(cursor, consumer.start);
    let consumer_arguments =
        consumer.start + command_name_length(cursor, consumer.start)..consumer.end;
    let (arguments, path_names, appends, modelled_names) = match consumer_name.as_deref() {
        Some("out-file") => {
            let arguments = command_arguments(cursor, consumer_arguments, OUT_FILE_SWITCHES);
            let appends = arguments.has_switch("Append");
            (
                arguments,
                &["FilePath", "Path", "LiteralPath"][..],
                appends,
                OUT_FILE_MODELLED_PARAMETERS,
            )
        }
        Some(name @ ("add-content" | "set-content" | "ac" | "sc")) => (
            command_arguments(cursor, consumer_arguments, CONTENT_SWITCHES),
            &["Path", "LiteralPath"][..],
            matches!(name, "add-content" | "ac"),
            CONTENT_MODELLED_PARAMETERS,
        ),
        Some("tee-object" | "tee") => {
            let arguments = command_arguments(cursor, consumer_arguments, &["Append"]);
            let appends = arguments.has_switch("Append");
            (
                arguments,
                &["FilePath", "LiteralPath"][..],
                appends,
                &[][..],
            )
        }
        _ => return,
    };
    if let [Some(path)] = arguments.bound([path_names])
        && let Some(file) = runner_file_path(cursor, reading, bindings, path.clone())
    {
        let text = if arguments.has_switch("WhatIf") || !arguments.names_only(modelled_names) {
            WrittenText::Unknown
        } else {
            written_values(values, arguments.has_switch("NoNewline"))
        };
        reading.write_runner_file(file, write_mode(appends), text, cursor.source_range(path));
    }
}

/// A command that the reader does not model writes unknown text through a redirection or a
/// file command after it in the pipeline.
fn write_unknown_text_from_an_unmodelled_command(
    cursor: &TokenCursor<'_>,
    statement: &Range<usize>,
    producer: &Range<usize>,
    pipe: Option<usize>,
    reading: &mut ScriptReading,
    bindings: &RunnerFileBindings,
) {
    if let Some((operator, mode)) = redirection(cursor, producer) {
        let target_start = match mode {
            RunnerFileWriteMode::Append => operator + 2,
            RunnerFileWriteMode::Truncate => operator + 1,
        };
        if let Some(file) = runner_file_path(cursor, reading, bindings, target_start..producer.end)
        {
            reading.write_runner_file(
                file,
                mode,
                WrittenText::Unknown,
                cursor.source_range(target_start..producer.end),
            );
        }
        return;
    }
    if let Some(pipe) = pipe {
        write_piped_values(
            cursor,
            pipe + 1..statement.end,
            vec![WrittenText::Unknown],
            reading,
            bindings,
        );
    }
}

/// `-NoNewline` joins the values without a separator and adds no line feed after the last one.
fn written_values(values: Vec<WrittenText>, no_newline: bool) -> WrittenText {
    if no_newline {
        lines_of(values, Some(""), false)
    } else {
        lines_of(values, None, true)
    }
}

fn write_content_command(
    cursor: &TokenCursor<'_>,
    command: &Range<usize>,
    reading: &mut ScriptReading,
    bindings: &RunnerFileBindings,
    name: Option<&str>,
) {
    let arguments = command_arguments(
        cursor,
        command.start + command_name_length(cursor, command.start)..command.end,
        CONTENT_SWITCHES,
    );
    let [Some(path), Some(value)] = arguments.bound([&["Path", "LiteralPath"], &["Value"]]) else {
        return;
    };
    let Some(file) = runner_file_path(cursor, reading, bindings, path.clone()) else {
        return;
    };
    let values = literal_values(cursor, &values_of(cursor, &[value]));
    let text =
        if arguments.has_switch("WhatIf") || !arguments.names_only(CONTENT_MODELLED_PARAMETERS) {
            WrittenText::Unknown
        } else {
            written_values(values, arguments.has_switch("NoNewline"))
        };
    let appends = matches!(name, Some("add-content" | "ac"));
    reading.write_runner_file(file, write_mode(appends), text, cursor.source_range(path));
}
