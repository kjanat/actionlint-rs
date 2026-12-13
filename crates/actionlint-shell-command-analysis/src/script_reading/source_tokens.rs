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
    pub(crate) interpolations: Vec<Interpolation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Interpolation {
    pub(crate) range: Range<usize>,
    pub(crate) code_range: Range<usize>,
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
    /// A backslash keeps the next character from ending the string, and both stay in the value.
    RawWithEscapedQuotes,
    /// A character literal of C#, Go or Rust, such as `'"'` or `'\n'`, holds one character or
    /// one escape. A quote that starts no such literal, such as a Rust lifetime, is punctuation.
    OneCharacter,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BlockCommentSyntax {
    opening: &'static str,
    closing: &'static str,
    nests: bool,
}

pub(crate) const fn block_comment(
    opening: &'static str,
    closing: &'static str,
) -> BlockCommentSyntax {
    BlockCommentSyntax {
        opening,
        closing,
        nests: false,
    }
}

impl BlockCommentSyntax {
    /// A Rust block comment ends at the `*/` that matches its `/*`, past the comments it holds.
    ///
    /// - [The Rust Reference, Comments][comments]
    ///
    /// [comments]: https://doc.rust-lang.org/reference/comments.html
    pub(crate) const fn nesting(self) -> Self {
        Self {
            nests: true,
            ..self
        }
    }

    fn length_from_its_opening(&self, rest: &str) -> usize {
        let mut depth = 0_usize;
        let mut index = 0;
        while index < rest.len() {
            let here = &rest[index..];
            if (depth == 0 || self.nests) && here.starts_with(self.opening) {
                depth += 1;
                index += self.opening.len();
            } else if here.starts_with(self.closing) {
                depth -= 1;
                index += self.closing.len();
                if depth == 0 {
                    return index;
                }
            } else {
                index += here.chars().next().map_or(1, char::len_utf8);
            }
        }
        rest.len()
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LanguageSyntax {
    pub(crate) line_comments: &'static [&'static str],
    pub(crate) block_comments: &'static [BlockCommentSyntax],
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

fn template_starting_at(templates: &[Range<usize>], index: usize) -> Option<&Range<usize>> {
    templates
        .binary_search_by_key(&index, |template| template.start)
        .ok()
        .map(|found| &templates[found])
}

fn template_starts_within(templates: &[Range<usize>], range: Range<usize>) -> bool {
    let first = templates.partition_point(|template| template.start < range.start);
    templates
        .get(first)
        .is_some_and(|template| template.start < range.end)
}

pub(crate) fn tokens(text: &str, syntax: &LanguageSyntax) -> Vec<Token> {
    let templates = template_expression_ranges(text);
    let mut tokens = Vec::new();
    tokens_in(text, 0..text.len(), syntax, &templates, false, &mut tokens);
    tokens
}

/// The tokens of the script followed, after each string, by the tokens of the code that the
/// string interpolates.
pub(crate) fn tokens_with_interpolated_code(text: &str, syntax: &LanguageSyntax) -> Vec<Token> {
    let templates = template_expression_ranges(text);
    let mut tokens = Vec::new();
    tokens_in(text, 0..text.len(), syntax, &templates, true, &mut tokens);
    tokens
}

fn tokens_in(
    text: &str,
    range: Range<usize>,
    syntax: &LanguageSyntax,
    templates: &[Range<usize>],
    includes_interpolated_code: bool,
    tokens: &mut Vec<Token>,
) {
    let bytes = &text.as_bytes()[..range.end];
    let mut index = range.start;
    'scan: while index < bytes.len() {
        if let Some(template) = template_starting_at(templates, index) {
            tokens.push(Token {
                kind: TokenKind::Template,
                range: template.clone(),
            });
            index = template.end;
            continue;
        }
        let rest = &text[index..range.end];
        for comment in syntax.line_comments {
            if rest.starts_with(comment) {
                index += rest.find('\n').unwrap_or(rest.len());
                continue 'scan;
            }
        }
        for comment in syntax.block_comments {
            if rest.starts_with(comment.opening) {
                index += comment.length_from_its_opening(rest);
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
            if string.escapes == EscapeStyle::OneCharacter {
                let Some(end) = character_literal_end(text, content_start) else {
                    continue;
                };
                tokens.push(Token {
                    kind: TokenKind::Text(StringLiteral {
                        value: None,
                        content_range: content_start..end - 1,
                        interpolations: Vec::new(),
                    }),
                    range: index..end,
                });
                index = end;
                continue 'scan;
            }
            let (literal, end) = quoted_string(text, content_start, string, templates);
            let code_ranges: Vec<Range<usize>> = literal
                .interpolations
                .iter()
                .map(|interpolation| interpolation.code_range.clone())
                .collect();
            tokens.push(Token {
                kind: TokenKind::Text(literal),
                range: index..end,
            });
            if includes_interpolated_code {
                for code_range in code_ranges {
                    tokens_in(text, code_range, syntax, templates, true, tokens);
                }
            }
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
}

/// The end of an interpolation and the range of the code in it, from its first byte.
fn interpolation_at(
    text: &str,
    start: usize,
    interpolation: InterpolationStyle,
) -> Option<Interpolation> {
    let bytes = text.as_bytes();
    let braced = |opening_length: usize, opening: u8, closing: u8| {
        let code_start = start + opening_length;
        let mut depth = 1_usize;
        let mut index = code_start;
        while index < bytes.len() {
            match bytes[index] {
                byte if byte == opening => depth += 1,
                byte if byte == closing => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(Interpolation {
                            range: start..index + 1,
                            code_range: code_start..index,
                        });
                    }
                }
                _ => {}
            }
            index += 1;
        }
        None
    };
    let named = |name_start: usize, subscripts: bool, scope: bool| {
        let mut index = name_start;
        while index < bytes.len() && is_identifier_byte(bytes[index]) {
            index += 1;
        }
        if scope
            && bytes.get(index) == Some(&b':')
            && bytes
                .get(index + 1)
                .is_some_and(|next| is_identifier_byte(*next))
        {
            index += 1;
            while index < bytes.len() && is_identifier_byte(bytes[index]) {
                index += 1;
            }
        }
        while subscripts && matches!(bytes.get(index), Some(b'{' | b'[')) {
            let (opening, closing) = if bytes[index] == b'{' {
                (b'{', b'}')
            } else {
                (b'[', b']')
            };
            let mut depth = 0_usize;
            while index < bytes.len() {
                if bytes[index] == opening {
                    depth += 1;
                } else if bytes[index] == closing {
                    depth -= 1;
                    if depth == 0 {
                        index += 1;
                        break;
                    }
                }
                index += 1;
            }
        }
        Some(Interpolation {
            range: start..index,
            code_range: start..index,
        })
    };
    match interpolation {
        InterpolationStyle::NoInterpolation => None,
        InterpolationStyle::DollarBrace => braced(2, b'{', b'}'),
        InterpolationStyle::HashBrace => braced(2, b'{', b'}'),
        InterpolationStyle::Brace => braced(1, b'{', b'}'),
        InterpolationStyle::DollarNameOrParenthesis => match bytes.get(start + 1) {
            Some(b'(') => braced(2, b'(', b')'),
            Some(b'{') => braced(2, b'{', b'}').map(|variable| Interpolation {
                code_range: variable.range.clone(),
                ..variable
            }),
            _ => named(start + 1, true, true),
        },
        InterpolationStyle::PerlSigil => match bytes.get(start + 1) {
            Some(b'{') => braced(2, b'{', b'}').map(|variable| Interpolation {
                code_range: variable.range.clone(),
                ..variable
            }),
            _ => named(start + 1, true, false),
        },
    }
}

fn character_literal_end(text: &str, content_start: usize) -> Option<usize> {
    let rest = text.get(content_start..)?;
    if let Some(escape) = rest.strip_prefix('\\') {
        let closing = escape
            .char_indices()
            .take(11)
            .take_while(|(_, character)| *character != '\n')
            .find(|(_, character)| *character == '\'')?
            .0;
        return Some(content_start + 1 + closing + 1);
    }
    let character = rest
        .chars()
        .next()
        .filter(|character| !matches!(character, '\'' | '\n'))?;
    rest[character.len_utf8()..]
        .starts_with('\'')
        .then_some(content_start + character.len_utf8() + 1)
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
    let mut interpolations = Vec::new();
    let mut index = content_start;
    while index < bytes.len() {
        if let Some(template) = template_starting_at(templates, index) {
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
                    interpolations,
                },
                index + syntax.closing.len(),
            );
        }
        if syntax.interpolation == InterpolationStyle::Brace
            && (rest.starts_with("{{") || rest.starts_with("}}"))
        {
            value.push_str(&rest[..1]);
            index += 2;
            continue;
        }
        if interpolates_at(rest, syntax.interpolation) {
            known = false;
            if let Some(interpolation) = interpolation_at(text, index, syntax.interpolation) {
                index = interpolation.range.end.max(index + 1);
                interpolations.push(interpolation);
                continue;
            }
        }
        let character = rest.chars().next().unwrap_or('\0');
        let escape = match syntax.escapes {
            EscapeStyle::Backslash
            | EscapeStyle::BackslashBeforeQuoteOrBackslash
            | EscapeStyle::RawWithEscapedQuotes
            | EscapeStyle::OneCharacter => '\\',
            EscapeStyle::Backtick => '`',
            EscapeStyle::DoubledQuote | EscapeStyle::Raw => '\0',
        };
        if escape != '\0' && character == escape {
            let escaped = rest[1..].chars().next();
            let escaped_end = index + 1 + escaped.map_or(0, char::len_utf8);
            if template_starts_within(templates, index + 1..escaped_end) {
                known = false;
                index += 1;
                continue;
            }
            match (syntax.escapes, escaped) {
                (_, None) => {
                    index += 1;
                }
                (EscapeStyle::RawWithEscapedQuotes, Some(escaped)) => {
                    value.push('\\');
                    value.push(escaped);
                    index += 1 + escaped.len_utf8();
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
            interpolations,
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
        InterpolationStyle::Brace => rest.starts_with('{'),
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
        let end = range
            .clone()
            .map(|index| self.range(index).end)
            .max()
            .unwrap_or(0);
        self.range(range.start).start..end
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
        match (written_as_is, access) {
            (true, access) => access,
            (false, EnvironmentVariableAccess::Read) => {
                EnvironmentVariableAccess::ReadWithEscapedSpelling
            }
            (
                false,
                EnvironmentVariableAccess::Set
                | EnvironmentVariableAccess::OtherForm
                | EnvironmentVariableAccess::ReadWithEscapedSpelling,
            ) => EnvironmentVariableAccess::OtherForm,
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

    pub(crate) fn unbind(&mut self, variable: &str) {
        self.bindings.retain(|(bound, _)| bound != variable);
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
    if significant.len() == 1
        && let Some(reference) = cursor
            .word(significant.start)
            .and_then(|word| bindings.lookup(word))
    {
        return Some(reference);
    }
    let source_range = cursor.source_range(range);
    let (file, mention) = reading
        .environment_variables
        .iter()
        .filter(|mention| {
            reads_the_variable(mention.access)
                && source_range.start <= mention.name_byte_range.start
                && mention.name_byte_range.end <= source_range.end
        })
        .find_map(|mention| Some((RunnerFile::named(&mention.name)?, mention)))?;
    is_the_whole_lookup(cursor, significant, &mention.name_byte_range)
        .then_some(RunnerFileReference::Path(file))
}

fn reads_the_variable(access: EnvironmentVariableAccess) -> bool {
    match access {
        EnvironmentVariableAccess::Read | EnvironmentVariableAccess::ReadWithEscapedSpelling => {
            true
        }
        EnvironmentVariableAccess::Set | EnvironmentVariableAccess::OtherForm => false,
    }
}

const PATH_TRANSFORMING_PUNCTUATION: &[u8] = b"+-*/%|&<>,";

fn is_the_whole_lookup(
    cursor: &TokenCursor<'_>,
    significant: Range<usize>,
    mention: &Range<usize>,
) -> bool {
    let mention_token = (significant.clone()).find(|index| {
        let range = cursor.range(*index);
        range.start <= mention.start && mention.end <= range.end
    });
    let wraps_the_lookup = |index: usize| {
        mention_token.is_some_and(|mention_token| index + 1 < mention_token)
            && (cursor.is_punctuation(index, b'(') || cursor.is_punctuation(index, b'['))
    };
    if (significant.clone()).any(wraps_the_lookup) {
        return false;
    }
    let mut index = significant.start;
    while index < significant.end {
        let range = cursor.range(index);
        let encloses_the_mention = range.start <= mention.start && mention.end <= range.end;
        if encloses_the_mention
            && let Some(literal) = cursor.text(index)
            && !literal.interpolations.is_empty()
        {
            let only_the_lookup = matches!(
                literal.interpolations.as_slice(),
                [interpolation] if interpolation.range == literal.content_range
            );
            if !only_the_lookup {
                return false;
            }
        }
        let after_the_mention = range.start >= mention.end;
        match &cursor.tokens[index].kind {
            TokenKind::Punctuation(byte) if PATH_TRANSFORMING_PUNCTUATION.contains(byte) => {
                return false;
            }
            TokenKind::Punctuation(b'.')
                if after_the_mention
                    && cursor.word(index + 1).is_some()
                    && cursor.is_punctuation(index + 2, b'(')
                    && cursor.is_punctuation(index + 3, b')') =>
            {
                index += 4;
                continue;
            }
            TokenKind::Punctuation(b')' | b']' | b'}' | b'!' | b'?') => {}
            TokenKind::Word(_) | TokenKind::Text(_) | TokenKind::Punctuation(_)
                if after_the_mention =>
            {
                return false;
            }
            TokenKind::Word(_)
            | TokenKind::Text(_)
            | TokenKind::Punctuation(_)
            | TokenKind::LineBreak
            | TokenKind::Template => {}
        }
        index += 1;
    }
    true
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenMode {
    ReadOnly,
    Write(RunnerFileWriteMode),
    /// `r+` writes over the start of the file, and a computed mode is unknown until run time.
    UnknownWrites,
}

/// Python `open`, Ruby `File.open` and PHP `fopen` read the mode as letters: `a` appends, `w`
/// and `x` truncate, and `+` or the `c` of PHP write without truncating.
pub(crate) fn open_mode_of_letters(letters: &str) -> OpenMode {
    if letters.contains('a') {
        OpenMode::Write(RunnerFileWriteMode::Append)
    } else if letters.contains('w') || letters.contains('x') {
        OpenMode::Write(RunnerFileWriteMode::Truncate)
    } else if letters.contains('+') || letters.contains('c') {
        OpenMode::UnknownWrites
    } else {
        OpenMode::ReadOnly
    }
}

pub(crate) fn bind_opened_file(
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
    handle: &str,
    file: RunnerFile,
    mode: OpenMode,
    range: Range<usize>,
) {
    match mode {
        OpenMode::ReadOnly => bindings.unbind(handle),
        OpenMode::Write(mode) => open_runner_file(reading, bindings, handle, file, mode, range),
        OpenMode::UnknownWrites => {
            reading.write_runner_file(
                file,
                RunnerFileWriteMode::Append,
                WrittenText::Unknown,
                range,
            );
            bindings.bind(handle, RunnerFileReference::OpenHandle(file));
        }
    }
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

/// A `{ ... }` block and whether its code runs exactly once, in order, whenever the code around
/// it runs.
struct BracedBlock {
    range: Range<usize>,
    runs_once: bool,
}

/// The tokens from the start of the statement that a `{` opens a block for, up to that `{`.
fn block_header(tokens: &[Token], opening: usize) -> &[Token] {
    let start = tokens[..opening]
        .iter()
        .rposition(|token| {
            matches!(
                token.kind,
                TokenKind::Punctuation(b';' | b'{' | b'}') | TokenKind::LineBreak
            )
        })
        .map_or(0, |boundary| boundary + 1);
    &tokens[start..opening]
}

fn braced_blocks(tokens: &[Token], runs_once: impl Fn(&[Token]) -> bool) -> Vec<BracedBlock> {
    let mut blocks = Vec::new();
    let mut open: Vec<(usize, bool)> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Punctuation(b'{') => {
                open.push((token.range.start, runs_once(block_header(tokens, index))));
            }
            TokenKind::Punctuation(b'}') => {
                if let Some((start, runs_once)) = open.pop() {
                    blocks.push(BracedBlock {
                        range: start..token.range.end,
                        runs_once,
                    });
                }
            }
            TokenKind::Word(_)
            | TokenKind::Text(_)
            | TokenKind::Punctuation(_)
            | TokenKind::LineBreak
            | TokenKind::Template => {}
        }
    }
    for (start, runs_once) in open {
        blocks.push(BracedBlock {
            range: start..usize::MAX,
            runs_once,
        });
    }
    blocks
}

/// A write inside a function, a condition, a loop or another block that may run any number of
/// times has text the reader cannot know. `runs_once` names the blocks whose header makes them
/// run once, such as the body of `main`.
pub(crate) fn writes_in_braced_blocks_are_unknown(
    reading: &mut ScriptReading,
    tokens: &[Token],
    runs_once: impl Fn(&[Token]) -> bool,
) {
    let blocks = braced_blocks(tokens, runs_once);
    let conditional_ranges: Vec<Range<usize>> = blocks
        .iter()
        .filter(|block| !block.runs_once)
        .map(|block| block.range.clone())
        .collect();
    for write in &mut reading.runner_file_writes {
        let at = write.destination_byte_range.start;
        if conditional_ranges.iter().any(|range| range.contains(&at)) {
            write.text = WrittenText::Unknown;
        }
    }
    writes_through_conditional_bindings_are_unknown(reading, tokens, &conditional_ranges);
}

/// A name that a statement in `conditional_ranges` assigns holds its old value on a run that skips
/// the statement, and so does a name that a statement binds from such a name, such as a handle
/// that `open(path)` returns. A write in a statement that reads any of these names has unknown
/// text.
pub(crate) fn writes_through_conditional_bindings_are_unknown(
    reading: &mut ScriptReading,
    tokens: &[Token],
    conditional_ranges: &[Range<usize>],
) {
    let word = |index: usize| match tokens.get(index).map(|token| &token.kind) {
        Some(TokenKind::Word(word)) => Some(word.as_str()),
        _ => None,
    };
    let punctuation = |index: usize, byte: u8| {
        tokens
            .get(index)
            .is_some_and(|token| token.kind == TokenKind::Punctuation(byte))
    };
    let binds = |index: usize| {
        let assignment = if punctuation(index + 1, b':') {
            index + 2
        } else {
            index + 1
        };
        let assigned = punctuation(assignment, b'=')
            && !punctuation(assignment + 1, b'=')
            && !punctuation(assignment + 1, b'>')
            && !punctuation(assignment + 1, b'~')
            && !punctuation(index.wrapping_sub(1), b'.');
        let declared = matches!(
            word(index.wrapping_sub(1)),
            Some("as" | "my" | "our" | "local")
        );
        word(index).is_some() && (assigned || declared)
    };
    let mut bound: Vec<&str> = (0..tokens.len())
        .filter(|index| {
            binds(*index)
                && conditional_ranges
                    .iter()
                    .any(|range| range.contains(&tokens[*index].range.start))
        })
        .filter_map(word)
        .collect();
    let is_boundary = |token: &Token| {
        matches!(
            token.kind,
            TokenKind::Punctuation(b';' | b'{' | b'}') | TokenKind::LineBreak
        )
    };
    let mut statements: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    for end in (0..=tokens.len()).filter(|end| tokens.get(*end).is_none_or(is_boundary)) {
        if start < end {
            statements.push(start..end);
        }
        start = end + 1;
    }
    loop {
        let before = bound.len();
        for statement in &statements {
            let reads_a_bound_name = statement
                .clone()
                .any(|index| word(index).is_some_and(|name| bound.contains(&name)));
            if reads_a_bound_name {
                for index in statement.clone().filter(|index| binds(*index)) {
                    if let Some(name) = word(index)
                        && !bound.contains(&name)
                    {
                        bound.push(name);
                    }
                }
            }
        }
        if bound.len() == before {
            break;
        }
    }
    for write in &mut reading.runner_file_writes {
        let at = write.destination_byte_range.start;
        let through_a_conditional_binding = statements.iter().any(|statement| {
            let source = tokens[statement.start].range.start..tokens[statement.end - 1].range.end;
            source.contains(&at)
                && statement
                    .clone()
                    .any(|index| word(index).is_some_and(|name| bound.contains(&name)))
        });
        if through_a_conditional_binding {
            write.text = WrittenText::Unknown;
        }
    }
}

/// Whether the header holds `word` followed by `(`, such as `func main(`.
pub(crate) fn header_declares(header: &[Token], keyword: &str, name: &str) -> bool {
    header.windows(3).any(|window| {
        matches!(&window[0].kind, TokenKind::Word(word) if word == keyword)
            && matches!(&window[1].kind, TokenKind::Word(word) if word == name)
            && matches!(window[2].kind, TokenKind::Punctuation(b'('))
    })
}

pub(crate) fn header_starts_with(header: &[Token], words: &[&str]) -> bool {
    header.first().is_some_and(
        |token| matches!(&token.kind, TokenKind::Word(word) if words.contains(&word.as_str())),
    )
}

/// A write in a statement that a condition, a loop or a short-circuit operator guards, such as
/// `print $fh "x" if $verbose;` or `ok && fs.appendFileSync(path, x)`, may not run, and its text
/// is unknown. `|| die`, `or die`, `|| exit` and `|| throw` stop the script and guard nothing.
pub(crate) fn writes_in_guarded_statements_are_unknown(
    reading: &mut ScriptReading,
    tokens: &[Token],
    guard_words: &[&str],
) {
    let is_boundary = |token: &Token| {
        matches!(
            token.kind,
            TokenKind::Punctuation(b';' | b'{' | b'}') | TokenKind::LineBreak
        )
    };
    let mut guarded_statements: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    for end in (0..=tokens.len()).filter(|end| tokens.get(*end).is_none_or(is_boundary)) {
        if start < end && statement_is_guarded(&tokens[start..end], guard_words) {
            guarded_statements.push(tokens[start].range.start..tokens[end - 1].range.end);
        }
        start = end + 1;
    }
    for write in &mut reading.runner_file_writes {
        let at = write.destination_byte_range.start;
        if guarded_statements
            .iter()
            .any(|statement| statement.contains(&at))
        {
            write.text = WrittenText::Unknown;
        }
    }
    writes_through_conditional_bindings_are_unknown(reading, tokens, &guarded_statements);
}

fn statement_is_guarded(statement: &[Token], guard_words: &[&str]) -> bool {
    let stops_the_script = |index: usize| {
        statement[index..]
            .iter()
            .find_map(|token| match &token.kind {
                TokenKind::Word(word) => Some(word.as_str()),
                TokenKind::Punctuation(b'|' | b'&') => None,
                TokenKind::Text(_)
                | TokenKind::Punctuation(_)
                | TokenKind::LineBreak
                | TokenKind::Template => Some(""),
            })
            .is_some_and(|word| matches!(word, "die" | "exit" | "throw" | "croak"))
    };
    statement
        .iter()
        .enumerate()
        .any(|(index, token)| match &token.kind {
            TokenKind::Word(word) if word == "or" => !stops_the_script(index + 1),
            TokenKind::Word(word) => guard_words.contains(&word.as_str()),
            TokenKind::Punctuation(b'?') => !matches!(
                statement.get(index + 1).map(|next| &next.kind),
                Some(TokenKind::Punctuation(b'.'))
            ),
            TokenKind::Punctuation(operator @ (b'&' | b'|')) => {
                let doubled = statement
                    .get(index + 1)
                    .is_some_and(|next| next.kind == TokenKind::Punctuation(*operator));
                doubled && !stops_the_script(index + 2)
            }
            TokenKind::Text(_)
            | TokenKind::Punctuation(_)
            | TokenKind::LineBreak
            | TokenKind::Template => false,
        })
}

/// Parts of the names of calls that write to a file they receive, such as `syswrite`, `fprintf`,
/// `fputcsv`, `io.WriteString`, `writelines`, `copyfile` or `ftruncate`, or that move the
/// position of the next write, such as `seek` or `rewind`.
const WRITING_CALL_NAME_PARTS: [&str; 12] = [
    "write", "append", "put", "print", "copy", "move", "rename", "dump", "save", "truncate",
    "seek", "rewind",
];

/// A call whose name says that it writes writes unknown text to a runner file that it receives
/// as its receiver or as an argument, unless the reader recorded a write of that call.
pub(crate) fn write_through_unmodelled_call(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &RunnerFileBindings,
) {
    let Some(name) = cursor.word(index) else {
        return;
    };
    let lowercase = name.to_ascii_lowercase();
    if !WRITING_CALL_NAME_PARTS
        .iter()
        .any(|part| lowercase.contains(part))
    {
        return;
    }
    let writes_to_a_standard_stream = index >= 2
        && cursor.is_punctuation(index - 1, b'.')
        && cursor.word(index - 2).is_some_and(|stream| {
            matches!(
                stream.to_ascii_lowercase().trim_start_matches('$'),
                "stderr" | "stdout"
            )
        });
    if writes_to_a_standard_stream {
        return;
    }
    let receiver = if index >= 2 && cursor.is_punctuation(index - 1, b'.') {
        Some(index - 2)
    } else if index >= 3
        && cursor.is_punctuation(index - 1, b'>')
        && cursor.is_punctuation(index - 2, b'-')
    {
        Some(index - 3)
    } else {
        None
    };
    let receiver_file = receiver.and_then(|receiver| {
        runner_file_reference(cursor, reading, bindings, receiver..receiver + 1)
    });
    let (arguments, last) = if cursor.is_punctuation(index + 1, b'(') {
        match cursor.arguments(index + 1) {
            Some((arguments, after_closing)) => (arguments, after_closing - 1),
            None => (Vec::new(), index),
        }
    } else {
        (std::iter::once(index + 1..index + 2).collect(), index + 1)
    };
    let call_start = receiver.unwrap_or(index);
    let call_source = cursor.range(call_start).start..cursor.range(last).end;
    if reading
        .runner_file_writes
        .iter()
        .any(|write| call_source.contains(&write.destination_byte_range.start))
        || binds_its_result(cursor, bindings, call_start)
    {
        return;
    }
    let argument_file = arguments.into_iter().find_map(|argument| {
        let named = cursor.word(argument.start).is_some()
            && (cursor.is_punctuation(argument.start + 1, b'=')
                && !cursor.is_punctuation(argument.start + 2, b'=')
                || cursor.is_punctuation(argument.start + 1, b':')
                    && !cursor.is_punctuation(argument.start + 2, b':'));
        let value = if named {
            argument.start + 2..argument.end
        } else {
            argument
        };
        runner_file_reference(cursor, reading, bindings, value)
    });
    let file = match receiver_file.or(argument_file) {
        Some(RunnerFileReference::Path(file) | RunnerFileReference::OpenHandle(file)) => file,
        None => return,
    };
    reading.write_runner_file(
        file,
        RunnerFileWriteMode::Append,
        WrittenText::Unknown,
        cursor.range(index),
    );
}

/// Whether the statement assigns the call that starts at `call_start` to a variable that the reader
/// bound to a runner file, such as `var writer = File.AppendText(path)`.
fn binds_its_result(
    cursor: &TokenCursor<'_>,
    bindings: &RunnerFileBindings,
    call_start: usize,
) -> bool {
    let statement_start = cursor.tokens[..call_start]
        .iter()
        .rposition(|token| {
            matches!(
                token.kind,
                TokenKind::Punctuation(b';' | b'{' | b'}') | TokenKind::LineBreak
            )
        })
        .map_or(0, |boundary| boundary + 1);
    let assigns =
        (statement_start..call_start).any(|position| cursor.is_punctuation(position, b'='));
    assigns
        && (statement_start..call_start).any(|position| {
            cursor
                .word(position)
                .is_some_and(|word| bindings.lookup(word).is_some())
        })
}

/// Runs a reader's step for the token at `index`, then reads a writing call that the step did
/// not record as a write of unknown text.
pub(crate) fn read_with_unmodelled_call_fallback(
    cursor: &TokenCursor<'_>,
    index: usize,
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
    read_output: impl FnOnce(&mut ScriptReading, &mut RunnerFileBindings),
) {
    let recorded = reading.runner_file_writes.len() + reading.standard_output.len();
    read_output(reading, bindings);
    if reading.runner_file_writes.len() + reading.standard_output.len() == recorded {
        write_through_unmodelled_call(cursor, index, reading, bindings);
    }
}

/// Perl and Ruby `print` writes `$,` between its values and `$\` after them. A script that names
/// either variable prints and appends text that the reader cannot know.
pub(crate) fn printed_text_is_unknown_with_output_separators(
    reading: &mut ScriptReading,
    tokens: &[Token],
) {
    let names_a_separator = tokens.windows(2).any(|pair| {
        pair[0].kind == TokenKind::Punctuation(b'$')
            && matches!(pair[1].kind, TokenKind::Punctuation(b',' | b'\\'))
            && pair[0].range.end == pair[1].range.start
    });
    if !names_a_separator {
        return;
    }
    for write in &mut reading.standard_output {
        write.text = WrittenText::Unknown;
    }
    for write in &mut reading.runner_file_writes {
        if write.mode == RunnerFileWriteMode::Append {
            write.text = WrittenText::Unknown;
        }
    }
}
