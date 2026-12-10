use std::ops::Range;

use actionlint_expression_syntax::scan_template_expressions;

use super::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReading, WrittenText,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TokenKind {
    Word(String),
    Text(StringLiteral),
    Punctuation(u8),
    LineBreak,
    Template,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StringLiteral {
    pub(crate) value: Option<String>,
    pub(crate) content_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) range: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EscapeStyle {
    Backslash,
    BackslashBeforeQuoteOrBackslash,
    DoubledQuote,
    Backtick,
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InterpolationStyle {
    NoInterpolation,
    DollarBrace,
    DollarNameOrParenthesis,
    HashBrace,
    Brace,
    PerlSigil,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct QuotedStringSyntax {
    pub(crate) prefix: &'static str,
    pub(crate) opening: &'static str,
    pub(crate) closing: &'static str,
    pub(crate) escapes: EscapeStyle,
    pub(crate) interpolation: InterpolationStyle,
}

pub(crate) const fn quoted(
    prefix: &'static str,
    opening: &'static str,
    closing: &'static str,
    escapes: EscapeStyle,
    interpolation: InterpolationStyle,
) -> QuotedStringSyntax {
    QuotedStringSyntax {
        prefix,
        opening,
        closing,
        escapes,
        interpolation,
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LanguageSyntax {
    pub(crate) line_comments: &'static [&'static str],
    pub(crate) block_comments: &'static [(&'static str, &'static str)],
    pub(crate) strings: &'static [QuotedStringSyntax],
    pub(crate) word_sigils: &'static [u8],
    pub(crate) prefixes_are_case_insensitive: bool,
}

pub(crate) fn template_expression_ranges(text: &str) -> Vec<Range<usize>> {
    let scan = scan_template_expressions(text);
    let mut ranges: Vec<Range<usize>> = scan
        .terminated_expressions
        .iter()
        .map(|location| {
            location.delimited_span.start().to_usize()..location.delimited_span.end().to_usize()
        })
        .collect();
    if let Some(unterminated) = scan.unterminated_expression {
        ranges.push(unterminated.opening_delimiter_span.start().to_usize()..text.len());
    }
    ranges
}

pub(crate) fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

pub(crate) fn tokens(text: &str, syntax: &LanguageSyntax) -> Vec<Token> {
    let bytes = text.as_bytes();
    let templates = template_expression_ranges(text);
    let mut tokens = Vec::new();
    let mut index = 0;
    'scan: while index < bytes.len() {
        if let Some(template) = templates.iter().find(|template| template.start == index) {
            tokens.push(Token {
                kind: TokenKind::Template,
                range: template.clone(),
            });
            index = template.end;
            continue;
        }
        let rest = &text[index..];
        for comment in syntax.line_comments {
            if rest.starts_with(comment) {
                index += rest.find('\n').unwrap_or(rest.len());
                continue 'scan;
            }
        }
        for (opening, closing) in syntax.block_comments {
            if let Some(after_opening) = rest.strip_prefix(opening) {
                index += after_opening
                    .find(closing)
                    .map_or(rest.len(), |end| opening.len() + end + closing.len());
                continue 'scan;
            }
        }
        for string in syntax.strings {
            let prefix_matches = if syntax.prefixes_are_case_insensitive {
                rest.len() >= string.prefix.len()
                    && rest.is_char_boundary(string.prefix.len())
                    && rest[..string.prefix.len()].eq_ignore_ascii_case(string.prefix)
            } else {
                rest.starts_with(string.prefix)
            };
            if !prefix_matches || !rest[string.prefix.len()..].starts_with(string.opening) {
                continue;
            }
            if !string.prefix.is_empty() && index > 0 && is_identifier_byte(bytes[index - 1]) {
                continue;
            }
            let content_start = index + string.prefix.len() + string.opening.len();
            let (literal, end) = quoted_string(text, content_start, string, &templates);
            tokens.push(Token {
                kind: TokenKind::Text(literal),
                range: index..end,
            });
            index = end;
            continue 'scan;
        }
        let byte = bytes[index];
        if byte == b'\n' {
            tokens.push(Token {
                kind: TokenKind::LineBreak,
                range: index..index + 1,
            });
            index += 1;
            continue;
        }
        if byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        let starts_with_sigil = syntax.word_sigils.contains(&byte)
            && bytes
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_alphabetic() || *next == b'_');
        if is_identifier_byte(byte) || starts_with_sigil {
            let start = index;
            index += 1;
            while index < bytes.len() && is_identifier_byte(bytes[index]) {
                index += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Word(text[start..index].to_owned()),
                range: start..index,
            });
            continue;
        }
        let width = text[index..].chars().next().map_or(1, char::len_utf8);
        tokens.push(Token {
            kind: TokenKind::Punctuation(if width == 1 { byte } else { 0 }),
            range: index..index + width,
        });
        index += width;
    }
    tokens
}

fn quoted_string(
    text: &str,
    content_start: usize,
    syntax: &QuotedStringSyntax,
    templates: &[Range<usize>],
) -> (StringLiteral, usize) {
    let bytes = text.as_bytes();
    let mut value = String::new();
    let mut known = true;
    let mut index = content_start;
    while index < bytes.len() {
        if let Some(template) = templates.iter().find(|template| template.start == index) {
            known = false;
            index = template.end;
            continue;
        }
        let rest = &text[index..];
        if let Some(after_closing) = rest.strip_prefix(syntax.closing) {
            if syntax.escapes == EscapeStyle::DoubledQuote
                && after_closing.starts_with(syntax.closing)
            {
                value.push_str(syntax.closing);
                index += 2 * syntax.closing.len();
                continue;
            }
            let content_end = index;
            return (
                StringLiteral {
                    value: known.then_some(value),
                    content_range: content_start..content_end,
                },
                index + syntax.closing.len(),
            );
        }
        if interpolates_at(rest, syntax.interpolation) {
            known = false;
        }
        let character = rest.chars().next().unwrap_or('\0');
        let escape = match syntax.escapes {
            EscapeStyle::Backslash | EscapeStyle::BackslashBeforeQuoteOrBackslash => '\\',
            EscapeStyle::Backtick => '`',
            EscapeStyle::DoubledQuote | EscapeStyle::Raw => '\0',
        };
        if escape != '\0' && character == escape {
            let escaped = rest[1..].chars().next();
            match (syntax.escapes, escaped) {
                (_, None) => {
                    index += 1;
                }
                (EscapeStyle::BackslashBeforeQuoteOrBackslash, Some(escaped)) => {
                    if escaped == '\\' || syntax.closing.starts_with(escaped) {
                        value.push(escaped);
                    } else {
                        value.push('\\');
                        value.push(escaped);
                    }
                    index += 1 + escaped.len_utf8();
                }
                (EscapeStyle::Backslash, Some('x'))
                    if let Some(code) = rest
                        .get(2..4)
                        .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
                        .and_then(|digits| u8::from_str_radix(digits, 16).ok()) =>
                {
                    value.push(char::from(code));
                    index += 4;
                }
                (_, Some(escaped)) => {
                    match escaped {
                        'n' => value.push('\n'),
                        't' => value.push('\t'),
                        'r' => value.push('\r'),
                        '0' => value.push('\0'),
                        'e' if syntax.escapes == EscapeStyle::Backtick => value.push('\u{1b}'),
                        '\\' | '\'' | '"' | '`' | '$' | '{' | '}' => value.push(escaped),
                        '\n' => {}
                        _ => known = false,
                    }
                    index += 1 + escaped.len_utf8();
                }
            }
            continue;
        }
        value.push(character);
        index += character.len_utf8().max(1);
    }
    (
        StringLiteral {
            value: None,
            content_range: content_start..bytes.len(),
        },
        bytes.len(),
    )
}

fn interpolates_at(rest: &str, interpolation: InterpolationStyle) -> bool {
    let next = rest.as_bytes().get(1).copied();
    match interpolation {
        InterpolationStyle::NoInterpolation => false,
        InterpolationStyle::DollarBrace => rest.starts_with("${"),
        InterpolationStyle::DollarNameOrParenthesis => {
            rest.starts_with('$')
                && next.is_some_and(|next| {
                    next.is_ascii_alphabetic() || matches!(next, b'_' | b'{' | b'(')
                })
        }
        InterpolationStyle::HashBrace => rest.starts_with("#{"),
        InterpolationStyle::Brace => rest.starts_with('{') && !rest.starts_with("{{"),
        InterpolationStyle::PerlSigil => {
            (rest.starts_with('$') || rest.starts_with('@'))
                && next.is_some_and(|next| {
                    next.is_ascii_alphabetic() || matches!(next, b'_' | b'{' | b':')
                })
        }
    }
}

pub(crate) struct TokenCursor<'tokens> {
    pub(crate) tokens: &'tokens [Token],
}

impl<'tokens> TokenCursor<'tokens> {
    pub(crate) fn new(tokens: &'tokens [Token]) -> Self {
        Self { tokens }
    }

    pub(crate) fn word(&self, index: usize) -> Option<&'tokens str> {
        match &self.tokens.get(index)?.kind {
            TokenKind::Word(word) => Some(word),
            TokenKind::Text(_)
            | TokenKind::Punctuation(_)
            | TokenKind::LineBreak
            | TokenKind::Template => None,
        }
    }

    pub(crate) fn is_word(&self, index: usize, expected: &str) -> bool {
        self.word(index) == Some(expected)
    }

    pub(crate) fn is_word_ignoring_case(&self, index: usize, expected: &str) -> bool {
        self.word(index)
            .is_some_and(|word| word.eq_ignore_ascii_case(expected))
    }

    pub(crate) fn is_punctuation(&self, index: usize, expected: u8) -> bool {
        matches!(
            self.tokens.get(index).map(|token| &token.kind),
            Some(TokenKind::Punctuation(byte)) if *byte == expected
        )
    }

    pub(crate) fn is_line_break(&self, index: usize) -> bool {
        matches!(
            self.tokens.get(index).map(|token| &token.kind),
            Some(TokenKind::LineBreak)
        )
    }

    pub(crate) fn text(&self, index: usize) -> Option<&'tokens StringLiteral> {
        match &self.tokens.get(index)?.kind {
            TokenKind::Text(literal) => Some(literal),
            TokenKind::Word(_)
            | TokenKind::Punctuation(_)
            | TokenKind::LineBreak
            | TokenKind::Template => None,
        }
    }

    pub(crate) fn range(&self, index: usize) -> Range<usize> {
        self.tokens
            .get(index)
            .map_or(0..0, |token| token.range.clone())
    }

    pub(crate) fn sequence(&self, index: usize, parts: &[&str]) -> bool {
        parts.iter().enumerate().all(|(offset, part)| {
            let position = index + offset;
            match part.as_bytes() {
                [byte] if !is_identifier_byte(*byte) && *byte != b'$' => {
                    self.is_punctuation(position, *byte)
                }
                _ => self.is_word(position, part),
            }
        })
    }

    pub(crate) fn arguments(&self, opening: usize) -> Option<(Vec<Range<usize>>, usize)> {
        let (open, close) = match self.tokens.get(opening)?.kind {
            TokenKind::Punctuation(b'(') => (b'(', b')'),
            TokenKind::Punctuation(b'[') => (b'[', b']'),
            TokenKind::Punctuation(b'{') => (b'{', b'}'),
            TokenKind::Word(_)
            | TokenKind::Text(_)
            | TokenKind::Punctuation(_)
            | TokenKind::LineBreak
            | TokenKind::Template => return None,
        };
        let mut depth = 0;
        let mut arguments = Vec::new();
        let mut argument_start = opening + 1;
        let mut index = opening;
        while index < self.tokens.len() {
            match self.tokens[index].kind {
                TokenKind::Punctuation(byte)
                    if byte == open || matches!(byte, b'(' | b'[' | b'{') =>
                {
                    depth += 1;
                }
                TokenKind::Punctuation(byte)
                    if byte == close || matches!(byte, b')' | b']' | b'}') =>
                {
                    depth -= 1;
                    if depth == 0 {
                        if argument_start < index {
                            arguments.push(argument_start..index);
                        }
                        return Some((arguments, index + 1));
                    }
                }
                TokenKind::Punctuation(b',') if depth == 1 => {
                    arguments.push(argument_start..index);
                    argument_start = index + 1;
                }
                TokenKind::Word(_)
                | TokenKind::Text(_)
                | TokenKind::Punctuation(_)
                | TokenKind::LineBreak
                | TokenKind::Template => {}
            }
            index += 1;
        }
        None
    }

    pub(crate) fn significant_range(&self, range: Range<usize>) -> Range<usize> {
        let mut start = range.start;
        let mut end = range.end;
        while start < end && self.is_line_break(start) {
            start += 1;
        }
        while end > start && self.is_line_break(end - 1) {
            end -= 1;
        }
        start..end
    }

    pub(crate) fn literal_argument(&self, range: Range<usize>) -> Option<&'tokens StringLiteral> {
        let range = self.significant_range(range);
        if range.len() == 1 {
            self.text(range.start)
        } else {
            None
        }
    }

    pub(crate) fn literal_value(&self, range: Range<usize>) -> WrittenText {
        match self
            .literal_argument(range)
            .and_then(|literal| literal.value.clone())
        {
            Some(value) => WrittenText::Literal(value),
            None => WrittenText::Unknown,
        }
    }

    pub(crate) fn source_range(&self, range: Range<usize>) -> Range<usize> {
        let range = self.significant_range(range);
        if range.is_empty() {
            return 0..0;
        }
        self.range(range.start).start..self.range(range.end - 1).end
    }

    pub(crate) fn contains_word(&self, range: Range<usize>, expected: &str) -> bool {
        range.into_iter().any(|index| self.is_word(index, expected))
    }
}

pub(crate) fn mention_string_name(
    reading: &mut ScriptReading,
    source: &str,
    literal: &StringLiteral,
    access: EnvironmentVariableAccess,
) -> bool {
    let Some(value) = &literal.value else {
        return false;
    };
    let written_as_is = source.get(literal.content_range.clone()) == Some(value.as_str());
    reading.mention(
        value,
        literal.content_range.clone(),
        if written_as_is {
            access
        } else {
            EnvironmentVariableAccess::OtherForm
        },
    );
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunnerFileReference {
    Path(RunnerFile),
    OpenHandle(RunnerFile),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RunnerFileBindings {
    bindings: Vec<(String, RunnerFileReference)>,
}

impl RunnerFileBindings {
    pub(crate) fn bind(&mut self, variable: &str, reference: RunnerFileReference) {
        self.bindings.retain(|(bound, _)| bound != variable);
        self.bindings.push((variable.to_owned(), reference));
    }

    pub(crate) fn lookup(&self, variable: &str) -> Option<RunnerFileReference> {
        self.bindings
            .iter()
            .rev()
            .find(|(bound, _)| bound == variable)
            .map(|(_, reference)| *reference)
    }
}

pub(crate) fn runner_file_reference(
    cursor: &TokenCursor<'_>,
    reading: &ScriptReading,
    bindings: &RunnerFileBindings,
    range: Range<usize>,
) -> Option<RunnerFileReference> {
    let significant = cursor.significant_range(range.clone());
    if let Some(word) = significant
        .clone()
        .find_map(|index| cursor.word(index).and_then(|word| bindings.lookup(word)))
    {
        return Some(word);
    }
    runner_file_of_mentions(reading, cursor.source_range(range)).map(RunnerFileReference::Path)
}

pub(crate) fn runner_file_path(
    cursor: &TokenCursor<'_>,
    reading: &ScriptReading,
    bindings: &RunnerFileBindings,
    range: Range<usize>,
) -> Option<RunnerFile> {
    match runner_file_reference(cursor, reading, bindings, range)? {
        RunnerFileReference::Path(file) => Some(file),
        RunnerFileReference::OpenHandle(_) => None,
    }
}

pub(crate) fn open_handle(
    cursor: &TokenCursor<'_>,
    reading: &ScriptReading,
    bindings: &RunnerFileBindings,
    range: Range<usize>,
) -> Option<RunnerFile> {
    match runner_file_reference(cursor, reading, bindings, range)? {
        RunnerFileReference::OpenHandle(file) => Some(file),
        RunnerFileReference::Path(_) => None,
    }
}

/// Opening a runner file for writing without appending empties it.
pub(crate) fn open_runner_file(
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
    handle: &str,
    file: RunnerFile,
    mode: RunnerFileWriteMode,
    range: Range<usize>,
) {
    if mode == RunnerFileWriteMode::Truncate {
        reading.write_runner_file(
            file,
            RunnerFileWriteMode::Truncate,
            WrittenText::Literal(String::new()),
            range,
        );
    }
    bindings.bind(handle, RunnerFileReference::OpenHandle(file));
}

pub(crate) fn write_mode(appends: bool) -> RunnerFileWriteMode {
    if appends {
        RunnerFileWriteMode::Append
    } else {
        RunnerFileWriteMode::Truncate
    }
}

pub(crate) fn statement_end(cursor: &TokenCursor<'_>, start: usize) -> usize {
    let mut depth = 0_i32;
    for index in start..cursor.tokens.len() {
        match &cursor.tokens[index].kind {
            TokenKind::Punctuation(b'(' | b'[' | b'{') => depth += 1,
            TokenKind::Punctuation(b')' | b']' | b'}') => {
                if depth == 0 {
                    return index;
                }
                depth -= 1;
            }
            TokenKind::LineBreak if depth <= 0 && continues_a_method_chain(cursor, index) => {}
            TokenKind::Punctuation(b';') | TokenKind::LineBreak if depth <= 0 => return index,
            TokenKind::Word(_)
            | TokenKind::Text(_)
            | TokenKind::Punctuation(_)
            | TokenKind::LineBreak
            | TokenKind::Template => {}
        }
    }
    cursor.tokens.len()
}

fn continues_a_method_chain(cursor: &TokenCursor<'_>, line_break: usize) -> bool {
    let next = (line_break + 1..cursor.tokens.len()).find(|index| !cursor.is_line_break(*index));
    next.is_some_and(|next| cursor.is_punctuation(next, b'.'))
        || cursor.is_punctuation(line_break.wrapping_sub(1), b'.')
}

pub(crate) fn runner_file_of_mentions(
    reading: &ScriptReading,
    source_range: Range<usize>,
) -> Option<RunnerFile> {
    reading
        .environment_variables
        .iter()
        .filter(|mention| {
            mention.access == EnvironmentVariableAccess::Read
                && source_range.start <= mention.name_byte_range.start
                && mention.name_byte_range.end <= source_range.end
        })
        .find_map(|mention| RunnerFile::named(&mention.name))
}

pub(crate) fn append_marker(cursor: &TokenCursor<'_>, range: Range<usize>) -> bool {
    range.into_iter().any(|index| {
        cursor.word(index).is_some_and(|word| {
            word.eq_ignore_ascii_case("append")
                || word == "O_APPEND"
                || word == "FILE_APPEND"
                || word == "AppendText"
                || word == "AppendAllText"
        }) || cursor
            .text(index)
            .and_then(|literal| literal.value.as_deref())
            .is_some_and(|value| matches!(value, "a" | "a+" | "ab" | ">>" | "at"))
    })
}

pub(crate) fn with_newline(text: WrittenText) -> WrittenText {
    match text {
        WrittenText::Literal(mut text) => {
            text.push('\n');
            WrittenText::Literal(text)
        }
        WrittenText::Unknown => WrittenText::Unknown,
    }
}

pub(crate) fn joined_literals(
    parts: impl IntoIterator<Item = WrittenText>,
    separator: &str,
) -> WrittenText {
    let mut joined = Vec::new();
    for part in parts {
        match part {
            WrittenText::Literal(text) => joined.push(text),
            WrittenText::Unknown => return WrittenText::Unknown,
        }
    }
    WrittenText::Literal(joined.join(separator))
}
