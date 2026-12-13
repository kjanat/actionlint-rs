use std::ops::Range;

use super::source_tokens::{
    EscapeStyle, InterpolationStyle, LanguageSyntax, OpenMode, QuotedStringSyntax,
    RunnerFileBindings, RunnerFileReference, Token, TokenCursor, TokenKind, bind_opened_file,
    joined_literals, mention_string_name, open_handle, open_mode_of_letters, quoted,
    runner_file_path, statement_end, tokens, tokens_with_interpolated_code,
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
        EscapeStyle::RawWithEscapedQuotes,
        InterpolationStyle::NoInterpolation,
    )
}

const fn raw_formatted(prefix: &'static str, quote: &'static str) -> QuotedStringSyntax {
    quoted(
        prefix,
        quote,
        quote,
        EscapeStyle::RawWithEscapedQuotes,
        InterpolationStyle::Brace,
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
        raw_formatted("fr", "\"\"\""),
        raw_formatted("fr", "'''"),
        raw_formatted("fr", "\""),
        raw_formatted("fr", "'"),
        raw_formatted("rf", "\"\"\""),
        raw_formatted("rf", "'''"),
        raw_formatted("rf", "\""),
        raw_formatted("rf", "'"),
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
    let tokens = logical_lines(tokens(text, &SYNTAX));
    let cursor = TokenCursor::new(&tokens);
    let mut reading = ScriptReading::default();
    let code_tokens = logical_lines(tokens_with_interpolated_code(text, &SYNTAX));
    let code_cursor = TokenCursor::new(&code_tokens);
    let imports = os_imports(&code_cursor, code_tokens.len());
    for index in 0..code_tokens.len() {
        if !imports
            .statements
            .iter()
            .any(|statement| statement.contains(&index))
        {
            read_environment_access(text, &code_cursor, &imports, index, &mut reading);
        }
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
    for write in &mut reading.runner_file_writes {
        if !runs_on_every_run(text, write.destination_byte_range.start) {
            write.text = WrittenText::Unknown;
        }
    }
    let conditional_lines: Vec<Range<usize>> = tokens
        .iter()
        .filter(|token| !runs_on_every_run(text, token.range.start))
        .map(|token| token.range.clone())
        .collect();
    super::source_tokens::writes_through_conditional_bindings_are_unknown(
        &mut reading,
        &tokens,
        &conditional_lines,
    );
    reading
}

/// Python joins the lines inside parentheses, brackets and braces, and a line that ends in a
/// backslash with the next one, into one logical line.
///
/// - [The Python Language Reference, Line structure][lines]
///
/// [lines]: https://docs.python.org/3/reference/lexical_analysis.html#line-structure
fn logical_lines(tokens: Vec<Token>) -> Vec<Token> {
    let mut joined: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut depth = 0_usize;
    for token in tokens {
        match token.kind {
            TokenKind::Punctuation(b'(' | b'[' | b'{') => depth += 1,
            TokenKind::Punctuation(b')' | b']' | b'}') => depth = depth.saturating_sub(1),
            TokenKind::LineBreak if depth > 0 => continue,
            TokenKind::LineBreak
                if joined
                    .last()
                    .is_some_and(|last| last.kind == TokenKind::Punctuation(b'\\')) =>
            {
                joined.pop();
                continue;
            }
            TokenKind::Word(_)
            | TokenKind::Text(_)
            | TokenKind::Punctuation(_)
            | TokenKind::LineBreak
            | TokenKind::Template => {}
        }
        joined.push(token);
    }
    joined
}

/// A statement inside a `with` block runs with the code around it. A statement inside a `def`,
/// `if`, loop, `try` or other block may run another number of times, or not at all.
fn runs_on_every_run(text: &str, at: usize) -> bool {
    let line_start = text[..at].rfind('\n').map_or(0, |position| position + 1);
    let mut indentation = indentation_of(&text[line_start..]);
    for line in text[..line_start].lines().rev() {
        let code = line.trim_start();
        if code.is_empty() || code.starts_with('#') {
            continue;
        }
        let line_indentation = indentation_of(line);
        if line_indentation >= indentation {
            continue;
        }
        indentation = line_indentation;
        let header = code.strip_prefix("async ").unwrap_or(code).trim_start();
        let opens_a_with_block = header
            .strip_prefix("with")
            .is_some_and(|rest| rest.starts_with([' ', '\t', '(']));
        if !opens_a_with_block {
            return false;
        }
        if indentation == 0 {
            break;
        }
    }
    true
}

fn indentation_of(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OsModuleMember {
    Getenv,
    Putenv,
    Unsetenv,
    Environ,
}

impl OsModuleMember {
    /// `getenvb` and `environb` read the environment as bytes on POSIX systems.
    ///
    /// - [Python `os.getenvb`][getenvb]
    ///
    /// [getenvb]: https://docs.python.org/3/library/os.html#os.getenvb
    const ALL: [(&'static str, Self); 6] = [
        ("getenv", Self::Getenv),
        ("getenvb", Self::Getenv),
        ("putenv", Self::Putenv),
        ("unsetenv", Self::Unsetenv),
        ("environ", Self::Environ),
        ("environb", Self::Environ),
    ];

    fn named(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(member_name, _)| *member_name == name)
            .map(|(_, member)| *member)
    }

    fn access(self) -> Option<EnvironmentVariableAccess> {
        match self {
            Self::Getenv => Some(EnvironmentVariableAccess::Read),
            Self::Putenv | Self::Unsetenv => Some(EnvironmentVariableAccess::Set),
            Self::Environ => None,
        }
    }
}

struct OsImports {
    module_names: Vec<String>,
    members: Vec<(String, OsModuleMember)>,
    statements: Vec<Range<usize>>,
}

impl OsImports {
    fn is_module(&self, name: &str) -> bool {
        self.module_names.iter().any(|module| module == name)
    }

    fn member(&self, name: &str) -> Option<OsModuleMember> {
        self.members
            .iter()
            .rev()
            .find(|(local_name, _)| local_name == name)
            .map(|(_, member)| *member)
    }
}

fn os_imports(cursor: &TokenCursor<'_>, length: usize) -> OsImports {
    let mut imports = OsImports {
        module_names: vec!["os".to_owned()],
        members: Vec::new(),
        statements: Vec::new(),
    };
    for index in 0..length {
        let from_import = || {
            (0..index)
                .rev()
                .take_while(|before| !cursor.is_line_break(*before))
                .any(|before| cursor.is_word(before, "from"))
        };
        if cursor.is_word(index, "import") && !from_import() {
            let mut position = index + 1;
            while let Some(module) = cursor.word(position) {
                position += 1;
                let mut dotted = false;
                while cursor.is_punctuation(position, b'.') && cursor.word(position + 1).is_some() {
                    position += 2;
                    dotted = true;
                }
                if cursor.is_word(position, "as")
                    && let Some(alias) = cursor.word(position + 1)
                {
                    if module == "os" && !dotted {
                        imports.module_names.push(alias.to_owned());
                        imports.statements.push(index..position + 2);
                    }
                    position += 2;
                }
                if !cursor.is_punctuation(position, b',') {
                    break;
                }
                position += 1;
            }
        }
        if cursor.sequence(index, &["from", "os", "import"]) {
            let end = imported_members(cursor, &mut imports, index + 3);
            imports.statements.push(index..end);
        }
    }
    imports
}

fn imported_members(cursor: &TokenCursor<'_>, imports: &mut OsImports, start: usize) -> usize {
    let parenthesized = cursor.is_punctuation(start, b'(');
    let mut position = if parenthesized { start + 1 } else { start };
    loop {
        while parenthesized && cursor.is_line_break(position) {
            position += 1;
        }
        if cursor.is_punctuation(position, b'*') {
            imports.members.extend(
                OsModuleMember::ALL
                    .iter()
                    .map(|(name, member)| ((*name).to_owned(), *member)),
            );
            return position + 1;
        }
        let Some(name) = cursor.word(position) else {
            break;
        };
        let local_name = if cursor.is_word(position + 1, "as")
            && let Some(alias) = cursor.word(position + 2)
        {
            position += 3;
            alias
        } else {
            position += 1;
            name
        };
        if let Some(member) = OsModuleMember::named(name) {
            imports.members.push((local_name.to_owned(), member));
        }
        if !cursor.is_punctuation(position, b',') {
            break;
        }
        position += 1;
    }
    while parenthesized && cursor.is_line_break(position) {
        position += 1;
    }
    if parenthesized && cursor.is_punctuation(position, b')') {
        position + 1
    } else {
        position
    }
}

fn os_module_member_at(
    cursor: &TokenCursor<'_>,
    imports: &OsImports,
    index: usize,
) -> Option<(OsModuleMember, usize)> {
    if cursor.is_punctuation(index.wrapping_sub(1), b'.') {
        return None;
    }
    let word = cursor.word(index)?;
    if imports.is_module(word) && cursor.is_punctuation(index + 1, b'.') {
        let member = OsModuleMember::named(cursor.word(index + 2)?)?;
        return Some((member, index + 3));
    }
    if word == "environ" {
        return Some((OsModuleMember::Environ, index + 1));
    }
    Some((imports.member(word)?, index + 1))
}

fn assigned_at(cursor: &TokenCursor<'_>, index: usize) -> bool {
    cursor.is_punctuation(index, b'=') && !cursor.is_punctuation(index + 1, b'=')
}

fn read_environment_access(
    text: &str,
    cursor: &TokenCursor<'_>,
    imports: &OsImports,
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
    let Some((member, end)) = os_module_member_at(cursor, imports, index) else {
        return;
    };
    if let Some(access) = member.access() {
        if cursor.is_punctuation(end, b'(') {
            mention_first_argument(text, cursor, end, access, reading);
        } else {
            reading.unlisted(
                UnlistedEnvironmentReadForm::ComputedName,
                cursor.range(index).start..cursor.range(end - 1).end,
            );
        }
        return;
    }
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

fn open_mode(cursor: &TokenCursor<'_>, arguments: &[Range<usize>]) -> OpenMode {
    let keyword_mode =
        arguments
            .iter()
            .find_map(|argument| match keyword_argument(cursor, argument) {
                Some(("mode", value)) => Some(value),
                _ => None,
            });
    let positional_mode = || {
        arguments
            .get(1)
            .filter(|argument| keyword_argument(cursor, argument).is_none())
            .cloned()
    };
    let Some(mode) = keyword_mode.or_else(positional_mode) else {
        return OpenMode::ReadOnly;
    };
    match cursor.literal_value(mode) {
        WrittenText::Literal(letters) => open_mode_of_letters(&letters),
        WrittenText::Unknown => OpenMode::UnknownWrites,
    }
}

fn opened_file(
    cursor: &TokenCursor<'_>,
    reading: &ScriptReading,
    bindings: &RunnerFileBindings,
    open: usize,
) -> Option<(RunnerFile, OpenMode, usize)> {
    if !cursor.is_word(open, "open") || !cursor.is_punctuation(open + 1, b'(') {
        return None;
    }
    let (arguments, after) = cursor.arguments(open + 1)?;
    let file = runner_file_path(cursor, reading, bindings, arguments.first()?.clone())?;
    Some((file, open_mode(cursor, &arguments), after))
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
        bind_opened_file(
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
    if !cursor.is_word(index.wrapping_sub(1), "with")
        && !cursor.is_punctuation(index.wrapping_sub(1), b'=')
        && let Some((file, mode, after)) = opened_file(cursor, reading, bindings, index)
        && cursor.sequence(after, &[".", "write", "("])
        && let Some((arguments, _)) = cursor.arguments(after + 2)
        && let Some(first) = arguments.first()
    {
        let open_range = cursor.range(index).start..cursor.range(after - 1).end;
        match mode {
            OpenMode::ReadOnly => {}
            OpenMode::Write(mode) => reading.write_runner_file(
                file,
                mode,
                cursor.literal_value(first.clone()),
                open_range,
            ),
            OpenMode::UnknownWrites => reading.write_runner_file(
                file,
                RunnerFileWriteMode::Append,
                WrittenText::Unknown,
                open_range,
            ),
        }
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
