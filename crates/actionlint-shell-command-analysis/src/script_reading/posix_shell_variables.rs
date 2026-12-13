use std::ops::Range;

use super::source_tokens::{is_identifier_byte, template_expression_ranges};
use super::{EnvironmentVariableAccess, ScriptReading, UnlistedEnvironmentReadForm};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellVariableMentionForm {
    PlainExpansion,
    Assignment,
    OtherForm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellVariableMention {
    name: String,
    byte_range: Range<usize>,
    form: ShellVariableMentionForm,
}

/// Bash removes a backslash before a line break, outside single quotes, before it splits words.
///
/// - [Bash Reference Manual, Escape Character][escape]
///
/// [escape]: https://www.gnu.org/software/bash/manual/html_node/Escape-Character.html
const LINE_CONTINUATION: &[u8] = b"\\\n";

struct ScannedName {
    end: usize,
    name: String,
    split_by_line_continuation: bool,
}

pub(crate) fn read_variables(script: &str, reading: &mut ScriptReading) {
    let mut scanner = ShellScriptTextScanner::new(script);
    scanner.scan_range(0, script.len(), QuotingContext::Unquoted);
    for mention in scanner.mentions {
        reading.mention(
            &mention.name,
            mention.byte_range,
            match mention.form {
                ShellVariableMentionForm::PlainExpansion => EnvironmentVariableAccess::Read,
                ShellVariableMentionForm::Assignment => EnvironmentVariableAccess::Set,
                ShellVariableMentionForm::OtherForm => EnvironmentVariableAccess::OtherForm,
            },
        );
    }
    for (form, byte_range) in scanner.unlisted {
        reading.unlisted(form, byte_range);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuotingContext {
    Unquoted,
    DoubleQuoted,
    SingleQuoted,
    AnsiCQuoted,
    ExpandingHereDocumentBody,
    ExpansionOperandInsideDoubleQuotes,
    LiteralHereDocumentBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnquotedText {
    CommandText,
    ExpansionText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubstitutionEnd {
    NoEnd,
    ClosingParenthesis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingHereDocument {
    delimiter: Vec<u8>,
    strips_leading_tabs: bool,
    body_context: QuotingContext,
}

struct ShellScriptTextScanner<'script> {
    bytes: &'script [u8],
    template_expression_ranges: Vec<Range<usize>>,
    mentions: Vec<ShellVariableMention>,
    unlisted: Vec<(UnlistedEnvironmentReadForm, Range<usize>)>,
    nesting_depth: usize,
}

/// Each command substitution, arithmetic expansion and expansion operand scans one level deeper.
const MOST_NESTED_SCANS_THE_READER_FOLLOWS: usize = 256;

impl<'script> ShellScriptTextScanner<'script> {
    fn new(script: &'script str) -> Self {
        Self {
            bytes: script.as_bytes(),
            template_expression_ranges: template_expression_ranges(script),
            mentions: Vec::new(),
            unlisted: Vec::new(),
            nesting_depth: 0,
        }
    }

    fn scan_range(&mut self, start: usize, end: usize, initial_context: QuotingContext) {
        self.scan(
            start,
            end,
            initial_context,
            UnquotedText::CommandText,
            SubstitutionEnd::NoEnd,
        );
    }

    fn scan_expansion_text(&mut self, start: usize, end: usize) {
        self.scan(
            start,
            end,
            QuotingContext::Unquoted,
            UnquotedText::ExpansionText,
            SubstitutionEnd::NoEnd,
        );
    }

    fn scan(
        &mut self,
        start: usize,
        end: usize,
        initial_context: QuotingContext,
        text: UnquotedText,
        substitution_end: SubstitutionEnd,
    ) -> usize {
        if self.nesting_depth >= MOST_NESTED_SCANS_THE_READER_FOLLOWS {
            self.unlisted.push((
                UnlistedEnvironmentReadForm::NestingDeeperThanTheReaderFollows,
                start..end,
            ));
            return end;
        }
        self.nesting_depth += 1;
        let scanned_until =
            self.scan_at_this_depth(start, end, initial_context, text, substitution_end);
        self.nesting_depth -= 1;
        scanned_until
    }

    fn scan_at_this_depth(
        &mut self,
        start: usize,
        end: usize,
        initial_context: QuotingContext,
        text: UnquotedText,
        substitution_end: SubstitutionEnd,
    ) -> usize {
        let command_text = text == UnquotedText::CommandText;
        let mut context = initial_context;
        let mut pending_here_documents: Vec<PendingHereDocument> = Vec::new();
        let mut index = start;
        let mut at_word_start = true;
        let mut at_command_start = true;
        let mut open_parentheses = 0_usize;
        let mut open_case_commands = 0_usize;
        while index < end {
            if let Some(template) = self
                .template_expression_ranges
                .iter()
                .find(|template| template.start == index)
            {
                index = template.end;
                at_word_start = false;
                continue;
            }
            let byte = self.bytes[index];
            let next_byte = self.bytes.get(index + 1).copied();
            if context == QuotingContext::Unquoted && byte == b'\\' && next_byte == Some(b'\n') {
                index += 2;
                continue;
            }
            if context == QuotingContext::Unquoted && command_text && at_command_start {
                if self.reserved_word_at(index, b"case") {
                    open_case_commands += 1;
                } else if self.reserved_word_at(index, b"esac") {
                    open_case_commands = open_case_commands.saturating_sub(1);
                }
            }
            let starts_the_next_word = context == QuotingContext::Unquoted
                && matches!(
                    byte,
                    b' ' | b'\t' | b'\n' | b'\r' | b';' | b'&' | b'|' | b'(' | b'`'
                );
            let blank = context == QuotingContext::Unquoted && matches!(byte, b' ' | b'\t');
            let starts_the_next_command = context == QuotingContext::Unquoted
                && matches!(byte, b'\n' | b';' | b'&' | b'|' | b'(' | b')');
            index = match (context, byte) {
                (QuotingContext::Unquoted, b'(')
                    if command_text
                        && at_word_start
                        && self.bytes[index..end].starts_with(b"((") =>
                {
                    self.index_after_arithmetic(index + 2, end)
                }
                (QuotingContext::Unquoted, b'(') => {
                    open_parentheses += 1;
                    index + 1
                }
                (QuotingContext::Unquoted, b')') if open_parentheses > 0 => {
                    open_parentheses -= 1;
                    index + 1
                }
                (QuotingContext::Unquoted, b')') if open_case_commands > 0 => index + 1,
                (QuotingContext::Unquoted, b')')
                    if substitution_end == SubstitutionEnd::ClosingParenthesis =>
                {
                    return index + 1;
                }
                (QuotingContext::Unquoted, b'\n') if !pending_here_documents.is_empty() => self
                    .scan_here_document_bodies(
                        index + 1,
                        end,
                        std::mem::take(&mut pending_here_documents),
                    ),
                (
                    QuotingContext::Unquoted
                    | QuotingContext::DoubleQuoted
                    | QuotingContext::ExpandingHereDocumentBody
                    | QuotingContext::ExpansionOperandInsideDoubleQuotes,
                    b'\\',
                ) => self.index_after_escaped_byte(index + 1),
                (QuotingContext::AnsiCQuoted, b'\\') => index + 2,
                (QuotingContext::Unquoted, b'\'') => {
                    context = QuotingContext::SingleQuoted;
                    index + 1
                }
                (QuotingContext::SingleQuoted | QuotingContext::AnsiCQuoted, b'\'')
                | (QuotingContext::DoubleQuoted, b'"') => {
                    context = QuotingContext::Unquoted;
                    index + 1
                }
                (QuotingContext::Unquoted, b'"') => {
                    context = QuotingContext::DoubleQuoted;
                    index + 1
                }
                (QuotingContext::Unquoted, b'$') if next_byte == Some(b'\'') => {
                    context = QuotingContext::AnsiCQuoted;
                    index + 2
                }
                (QuotingContext::Unquoted, b'#') if command_text && at_word_start => self.bytes
                    [index..end]
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(end, |offset| index + offset),
                (QuotingContext::Unquoted, b'<')
                    if command_text && self.bytes[index..end].starts_with(b"<<<") =>
                {
                    index + 3
                }
                (QuotingContext::Unquoted, b'<')
                    if command_text && self.bytes[index..end].starts_with(b"<<") =>
                {
                    match self.here_document_operator(index + 2, end) {
                        Some((here_document, after_delimiter)) => {
                            pending_here_documents.push(here_document);
                            after_delimiter
                        }
                        None => index + 2,
                    }
                }
                (
                    QuotingContext::Unquoted
                    | QuotingContext::DoubleQuoted
                    | QuotingContext::ExpandingHereDocumentBody
                    | QuotingContext::ExpansionOperandInsideDoubleQuotes,
                    b'$',
                ) if self.bytes[index..end].starts_with(b"$((") => {
                    self.index_after_arithmetic(index + 3, end)
                }
                (
                    QuotingContext::Unquoted
                    | QuotingContext::DoubleQuoted
                    | QuotingContext::ExpandingHereDocumentBody
                    | QuotingContext::ExpansionOperandInsideDoubleQuotes,
                    b'$',
                ) => self.index_after_parameter_expansion(index, end, context),
                (
                    QuotingContext::SingleQuoted
                    | QuotingContext::AnsiCQuoted
                    | QuotingContext::LiteralHereDocumentBody,
                    b'$',
                ) => self.index_after_literal_dollar_text(index),
                (_, byte) if is_identifier_byte(byte) => self.index_after_word(
                    index,
                    context,
                    context == QuotingContext::Unquoted && at_word_start && command_text,
                ),
                _ => index + 1,
            };
            at_word_start = starts_the_next_word;
            if !blank {
                at_command_start = starts_the_next_command;
            }
        }
        end
    }

    fn reserved_word_at(&self, index: usize, word: &[u8]) -> bool {
        self.bytes[index..].starts_with(word)
            && !self
                .bytes
                .get(index + word.len())
                .is_some_and(|byte| is_identifier_byte(*byte))
    }

    fn mention(
        &mut self,
        name_range: Range<usize>,
        scanned: ScannedName,
        form: ShellVariableMentionForm,
    ) {
        self.mentions.push(ShellVariableMention {
            name: scanned.name,
            byte_range: name_range,
            form: if scanned.split_by_line_continuation {
                ShellVariableMentionForm::OtherForm
            } else {
                form
            },
        });
    }

    fn index_after_escaped_byte(&self, escaped: usize) -> usize {
        match self.bytes.get(escaped) {
            Some(b'$') => self.index_after_literal_dollar_text(escaped),
            Some(byte) if is_identifier_byte(*byte) => escaped,
            Some(_) | None => escaped + 1,
        }
    }

    fn index_after_literal_dollar_text(&self, dollar: usize) -> usize {
        let mut name_start = dollar + 1;
        if self.bytes.get(name_start) == Some(&b'{') {
            name_start += 1;
            if matches!(self.bytes.get(name_start), Some(b'#' | b'!')) {
                name_start += 1;
            }
        }
        identifier_end(self.bytes, name_start).unwrap_or(name_start)
    }

    fn index_after_arithmetic(&mut self, inner_start: usize, end: usize) -> usize {
        let mut depth = 2_usize;
        let mut index = inner_start;
        while index < end {
            match self.bytes[index] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        self.scan_expansion_text(inner_start, index - 1);
                        return index + 1;
                    }
                }
                _ => {}
            }
            index += 1;
        }
        self.scan_expansion_text(inner_start, end);
        end
    }

    fn index_after_parameter_expansion(
        &mut self,
        dollar: usize,
        end: usize,
        enclosing_context: QuotingContext,
    ) -> usize {
        let after_dollar = after_line_continuations(self.bytes, dollar + 1);
        match self.bytes.get(after_dollar) {
            Some(b'$') => after_dollar + 1,
            Some(b'(') => self.scan(
                after_dollar + 1,
                end,
                QuotingContext::Unquoted,
                UnquotedText::CommandText,
                SubstitutionEnd::ClosingParenthesis,
            ),
            Some(b'{') => {
                let after_brace = after_dollar + 1;
                let prefix = self.bytes.get(after_brace).copied();
                let name_start = after_brace + usize::from(matches!(prefix, Some(b'#' | b'!')));
                let Some(scanned) = scanned_name(self.bytes, name_start, true) else {
                    let Some(parameter_end) =
                        special_or_positional_parameter_end(self.bytes, name_start)
                    else {
                        return after_brace;
                    };
                    if prefix == Some(b'!') {
                        self.unlisted.push((
                            UnlistedEnvironmentReadForm::IndirectExpansion,
                            dollar..parameter_end,
                        ));
                    }
                    return self.index_after_expansion_operand(
                        parameter_end,
                        end,
                        enclosing_context,
                    );
                };
                let name_end = scanned.end;
                let lists_names_with_this_prefix =
                    prefix == Some(b'!') && matches!(self.bytes.get(name_end), Some(b'*' | b'@'));
                if prefix == Some(b'!') {
                    self.unlisted.push((
                        if lists_names_with_this_prefix {
                            UnlistedEnvironmentReadForm::NamesWithPrefix(scanned.name.clone())
                        } else {
                            UnlistedEnvironmentReadForm::IndirectExpansion
                        },
                        dollar..name_end,
                    ));
                }
                self.mention(
                    name_start..name_end,
                    scanned,
                    if lists_names_with_this_prefix {
                        ShellVariableMentionForm::OtherForm
                    } else {
                        ShellVariableMentionForm::PlainExpansion
                    },
                );
                self.index_after_expansion_operand(name_end, end, enclosing_context)
            }
            Some(_) => match scanned_name(self.bytes, after_dollar, true) {
                Some(scanned) => {
                    let name_end = scanned.end;
                    let split = after_dollar != dollar + 1;
                    self.mention(
                        after_dollar..name_end,
                        ScannedName {
                            split_by_line_continuation: scanned.split_by_line_continuation || split,
                            ..scanned
                        },
                        ShellVariableMentionForm::PlainExpansion,
                    );
                    name_end
                }
                None => after_dollar,
            },
            None => after_dollar,
        }
    }

    fn index_after_word(
        &mut self,
        start: usize,
        context: QuotingContext,
        starts_an_unquoted_word: bool,
    ) -> usize {
        let joins_line_continuations = matches!(
            context,
            QuotingContext::Unquoted
                | QuotingContext::DoubleQuoted
                | QuotingContext::ExpandingHereDocumentBody
                | QuotingContext::ExpansionOperandInsideDoubleQuotes
        );
        let Some(scanned) = scanned_name(self.bytes, start, joins_line_continuations) else {
            return start
                + self.bytes[start..]
                    .iter()
                    .take_while(|byte| is_identifier_byte(**byte))
                    .count();
        };
        let end = scanned.end;
        let rest = &self.bytes[end..];
        let assigns =
            starts_an_unquoted_word && (rest.starts_with(b"=") || rest.starts_with(b"+="));
        self.mention(
            start..end,
            scanned,
            if assigns {
                ShellVariableMentionForm::Assignment
            } else {
                ShellVariableMentionForm::OtherForm
            },
        );
        end
    }

    fn index_after_expansion_operand(
        &mut self,
        operand_start: usize,
        end: usize,
        enclosing_context: QuotingContext,
    ) -> usize {
        let closing = closing_brace(self.bytes, operand_start, end);
        if enclosing_context == QuotingContext::Unquoted {
            self.scan_expansion_text(operand_start, closing);
        } else {
            self.scan(
                operand_start,
                closing,
                QuotingContext::ExpansionOperandInsideDoubleQuotes,
                UnquotedText::ExpansionText,
                SubstitutionEnd::NoEnd,
            );
        }
        (closing + 1).min(end)
    }

    fn here_document_operator(
        &self,
        after_operator: usize,
        end: usize,
    ) -> Option<(PendingHereDocument, usize)> {
        let mut index = after_operator;
        let strips_leading_tabs = self.bytes.get(index) == Some(&b'-');
        if strips_leading_tabs {
            index += 1;
        }
        while index < end && matches!(self.bytes[index], b' ' | b'\t') {
            index += 1;
        }
        let mut delimiter = Vec::new();
        let mut quoted = false;
        while index < end {
            match self.bytes[index] {
                b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')' => break,
                b'$' if self.bytes.get(index + 1) == Some(&b'\'') && index + 1 < end => {
                    quoted = true;
                    index =
                        self.index_after_ansi_c_quoted_delimiter(index + 2, end, &mut delimiter);
                }
                b'$' if self.bytes.get(index + 1) == Some(&b'"') && index + 1 < end => {
                    index += 1;
                }
                b'\'' => {
                    quoted = true;
                    let closing = self.bytes[index + 1..end]
                        .iter()
                        .position(|byte| *byte == b'\'')
                        .map_or(end, |offset| index + 1 + offset);
                    delimiter.extend_from_slice(&self.bytes[index + 1..closing]);
                    index = (closing + 1).min(end);
                }
                b'"' => {
                    quoted = true;
                    index += 1;
                    while index < end && self.bytes[index] != b'"' {
                        if self.bytes[index..end].starts_with(LINE_CONTINUATION) {
                            index += LINE_CONTINUATION.len();
                            continue;
                        }
                        let escapes_next = self.bytes[index] == b'\\'
                            && self.bytes[index + 1..end]
                                .first()
                                .is_some_and(|next| DOUBLE_QUOTED_ESCAPES.contains(next));
                        if escapes_next {
                            index += 1;
                        }
                        delimiter.push(self.bytes[index]);
                        index += 1;
                    }
                    index = (index + 1).min(end);
                }
                b'\\' if self.bytes[index..end].starts_with(LINE_CONTINUATION) => {
                    index += LINE_CONTINUATION.len();
                }
                b'\\' => {
                    quoted = true;
                    if let Some(escaped) = self.bytes.get(index + 1).filter(|_| index + 1 < end) {
                        delimiter.push(*escaped);
                    }
                    index += 2;
                }
                byte => {
                    delimiter.push(byte);
                    index += 1;
                }
            }
        }
        if delimiter.is_empty() && !quoted {
            return None;
        }
        Some((
            PendingHereDocument {
                delimiter,
                strips_leading_tabs,
                body_context: if quoted {
                    QuotingContext::LiteralHereDocumentBody
                } else {
                    QuotingContext::ExpandingHereDocumentBody
                },
            },
            index.min(end),
        ))
    }

    /// Bash decodes the escapes of an ANSI-C quoted delimiter, such as `$'EOF'`, before it
    /// compares body lines with it.
    ///
    /// - [Bash Reference Manual, ANSI-C Quoting][ansi-c-quoting]
    ///
    /// [ansi-c-quoting]: https://www.gnu.org/software/bash/manual/html_node/ANSI_002dC-Quoting.html
    fn index_after_ansi_c_quoted_delimiter(
        &self,
        content_start: usize,
        end: usize,
        delimiter: &mut Vec<u8>,
    ) -> usize {
        let mut index = content_start;
        while index < end {
            match self.bytes[index] {
                b'\'' => return index + 1,
                b'\\' if index + 1 < end => {
                    let escaped = self.bytes[index + 1];
                    match escaped {
                        b'n' => delimiter.push(b'\n'),
                        b't' => delimiter.push(b'\t'),
                        b'r' => delimiter.push(b'\r'),
                        b'\\' | b'\'' | b'"' | b'?' => delimiter.push(escaped),
                        other => delimiter.extend_from_slice(&[b'\\', other]),
                    }
                    index += 2;
                }
                byte => {
                    delimiter.push(byte);
                    index += 1;
                }
            }
        }
        end
    }

    /// The text of the body line that starts at `start`, and the index of the line break that
    /// ends it. In a body that expands, Bash removes a backslash before a line break and joins
    /// the lines around it before it compares the line with the delimiter.
    ///
    /// - [Bash Reference Manual, Here Documents][here-documents]
    ///
    /// [here-documents]: https://www.gnu.org/software/bash/manual/html_node/Redirections.html#Here-Documents
    fn logical_here_document_line(
        &self,
        start: usize,
        end: usize,
        joins_continued_lines: bool,
        strips_leading_tabs: bool,
    ) -> (Vec<u8>, usize) {
        let mut line = Vec::new();
        let mut position = start;
        loop {
            let line_end = self.bytes[position..end]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(end, |offset| position + offset);
            let mut physical = &self.bytes[position..line_end];
            if strips_leading_tabs {
                while let [b'\t', rest @ ..] = physical {
                    physical = rest;
                }
            }
            let trailing_backslashes = physical
                .iter()
                .rev()
                .take_while(|byte| **byte == b'\\')
                .count();
            let continues =
                joins_continued_lines && trailing_backslashes % 2 == 1 && line_end < end;
            if !continues {
                line.extend_from_slice(physical);
                return (line, line_end);
            }
            line.extend_from_slice(&physical[..physical.len() - 1]);
            position = line_end + 1;
        }
    }

    fn scan_here_document_bodies(
        &mut self,
        first_body_start: usize,
        end: usize,
        here_documents: Vec<PendingHereDocument>,
    ) -> usize {
        let mut position = first_body_start;
        for here_document in here_documents {
            let body_start = position;
            loop {
                if position >= end {
                    self.scan_range(body_start, end, here_document.body_context);
                    position = end;
                    break;
                }
                let (line, line_end) = self.logical_here_document_line(
                    position,
                    end,
                    here_document.body_context == QuotingContext::ExpandingHereDocumentBody,
                    here_document.strips_leading_tabs,
                );
                if line == here_document.delimiter {
                    self.scan_range(body_start, position, here_document.body_context);
                    position = (line_end + 1).min(end);
                    break;
                }
                position = line_end + 1;
            }
        }
        position
    }
}

/// Inside double quotes a backslash escapes only `$`, `` ` ``, `"`, `\` and a line break.
///
/// - [Bash Reference Manual, Double Quotes][double-quotes]
///
/// [double-quotes]: https://www.gnu.org/software/bash/manual/html_node/Double-Quotes.html
const DOUBLE_QUOTED_ESCAPES: &[u8] = b"$`\"\\\n";

fn closing_brace(bytes: &[u8], start: usize, end: usize) -> usize {
    let mut depth = 1_usize;
    let mut index = start;
    while index < end {
        match bytes[index] {
            b'\\' => index += 1,
            b'\'' => {
                index += bytes[index + 1..end]
                    .iter()
                    .position(|byte| *byte == b'\'')
                    .map_or(end - index, |offset| offset + 1);
            }
            b'"' => {
                index += 1;
                while index < end && bytes[index] != b'"' {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
            }
            b'$' if bytes.get(index + 1) == Some(&b'{') => {
                depth += 1;
                index += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return index;
                }
            }
            _ => {}
        }
        index += 1;
    }
    end
}

/// `$0` to `$9` and `${10}` onwards are positional parameters, and `@ * # ? - $ !` are special
/// parameters.
///
/// - [Bash Reference Manual, Shell Parameters][parameters]
///
/// [parameters]: https://www.gnu.org/software/bash/manual/html_node/Shell-Parameters.html
fn special_or_positional_parameter_end(bytes: &[u8], start: usize) -> Option<usize> {
    let first = *bytes.get(start)?;
    if first.is_ascii_digit() {
        return Some(
            start
                + bytes[start..]
                    .iter()
                    .take_while(|byte| byte.is_ascii_digit())
                    .count(),
        );
    }
    matches!(first, b'@' | b'*' | b'#' | b'?' | b'-' | b'$' | b'!').then_some(start + 1)
}

fn after_line_continuations(bytes: &[u8], mut index: usize) -> usize {
    while bytes[index..].starts_with(LINE_CONTINUATION) {
        index += LINE_CONTINUATION.len();
    }
    index
}

fn scanned_name(bytes: &[u8], start: usize, joins_line_continuations: bool) -> Option<ScannedName> {
    let first = *bytes.get(start)?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    let mut name = String::new();
    let mut index = start;
    let mut split_by_line_continuation = false;
    loop {
        while let Some(byte) = bytes.get(index).filter(|byte| is_identifier_byte(**byte)) {
            name.push(char::from(*byte));
            index += 1;
        }
        if !joins_line_continuations {
            break;
        }
        let continued = after_line_continuations(bytes, index);
        if continued == index
            || !bytes
                .get(continued)
                .is_some_and(|byte| is_identifier_byte(*byte))
        {
            break;
        }
        split_by_line_continuation = true;
        index = continued;
    }
    Some(ScannedName {
        end: index,
        name,
        split_by_line_continuation,
    })
}

fn identifier_end(bytes: &[u8], start: usize) -> Option<usize> {
    let first = *bytes.get(start)?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    Some(
        start
            + bytes[start..]
                .iter()
                .take_while(|byte| is_identifier_byte(**byte))
                .count(),
    )
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn forms_and_texts(script: &str) -> Vec<(ShellVariableMentionForm, &str)> {
        let mut scanner = ShellScriptTextScanner::new(script);
        scanner.scan_range(0, script.len(), QuotingContext::Unquoted);
        scanner
            .mentions
            .into_iter()
            .map(|mention| (mention.form, &script[mention.byte_range]))
            .collect()
    }

    #[test]
    fn a_parameter_expansion_is_a_plain_expansion_of_the_name_alone() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(r#"echo "$HEAD_REF" ${HEAD_REF}x $HEAD_REFS"#),
            expected: [
                (OtherForm, "echo"),
                (PlainExpansion, "HEAD_REF"),
                (PlainExpansion, "HEAD_REF"),
                (OtherForm, "x"),
                (PlainExpansion, "HEAD_REFS"),
            ]
        );
        similar_asserts::assert_eq!(
            actual: forms_and_texts("${A:-b} ${B#x} ${#C} ${!D} ${E[0]}"),
            expected: [
                (PlainExpansion, "A"),
                (OtherForm, "b"),
                (PlainExpansion, "B"),
                (OtherForm, "x"),
                (PlainExpansion, "C"),
                (PlainExpansion, "D"),
                (PlainExpansion, "E"),
            ]
        );
    }

    #[test]
    fn single_quotes_in_an_expansion_operand_inside_double_quotes_keep_its_dollar_sign_expanding() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(indoc! {r#"
                echo "${A:-'$B'}" ${C:-'$D'}
                cat <<EOF
                ${E:-'$F'}
                EOF
            "#}),
            expected: [
                (OtherForm, "echo"),
                (PlainExpansion, "A"),
                (PlainExpansion, "B"),
                (PlainExpansion, "C"),
                (OtherForm, "cat"),
                (PlainExpansion, "E"),
                (PlainExpansion, "F"),
            ]
        );
    }

    #[test]
    fn a_listing_of_names_by_prefix_and_bare_words_name_the_variable_in_another_form() {
        use ShellVariableMentionForm::OtherForm;
        similar_asserts::assert_eq!(
            actual: forms_and_texts("${!A*} ${!B@} unset C; jq -n '$ENV.D'"),
            expected: [
                (OtherForm, "A"),
                (OtherForm, "B"),
                (OtherForm, "unset"),
                (OtherForm, "C"),
                (OtherForm, "jq"),
                (OtherForm, "n"),
                (OtherForm, "D"),
            ]
        );
    }

    #[test]
    fn a_name_before_an_equals_sign_at_the_start_of_an_unquoted_word_is_an_assignment() {
        use ShellVariableMentionForm::{Assignment, OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(indoc! {r#"
                A=1
                export B+=x;C=2
                echo --flag=D
                (E=3)
                echo "F=4"
            "#}),
            expected: [
                (Assignment, "A"),
                (OtherForm, "export"),
                (Assignment, "B"),
                (OtherForm, "x"),
                (Assignment, "C"),
                (OtherForm, "echo"),
                (OtherForm, "flag"),
                (OtherForm, "D"),
                (Assignment, "E"),
                (OtherForm, "echo"),
                (OtherForm, "F"),
            ]
        );
        similar_asserts::assert_eq!(
            actual: forms_and_texts("$A=1"),
            expected: [(PlainExpansion, "A")]
        );
    }

    #[test]
    fn a_line_continuation_inside_a_name_joins_it_in_another_form() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        let script = concat!("echo $HEA\\\n", "D_REF $\\\n", "B ${C} 'E\\\n", "F'\n");
        let mut scanner = ShellScriptTextScanner::new(script);
        scanner.scan_range(0, script.len(), QuotingContext::Unquoted);
        similar_asserts::assert_eq!(
            actual: scanner
                .mentions
                .into_iter()
                .map(|mention| (mention.form, mention.name))
                .collect::<Vec<_>>(),
            expected: [
                (OtherForm, "echo".to_owned()),
                (OtherForm, "HEAD_REF".to_owned()),
                (OtherForm, "B".to_owned()),
                (PlainExpansion, "C".to_owned()),
                (OtherForm, "E".to_owned()),
                (OtherForm, "F".to_owned()),
            ]
        );
    }

    #[test]
    fn templates_digits_and_special_parameters_hold_no_name() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts("${{ env.A }}$B $1 2C $$D $? ${1} ${{ env.E"),
            expected: [(PlainExpansion, "B"), (OtherForm, "D")]
        );
        similar_asserts::assert_eq!(actual: forms_and_texts("echo $"), expected: [(OtherForm, "echo")]);
    }

    #[test]
    fn single_quotes_ansi_c_quotes_and_escapes_keep_a_dollar_sign_and_its_name_as_text() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(r#"echo '$A ${B}' "$C '$D'" $'it\'s $E' \$F "\$G" $H"#),
            expected: [
                (OtherForm, "echo"),
                (PlainExpansion, "C"),
                (PlainExpansion, "D"),
                (OtherForm, "it"),
                (OtherForm, "s"),
                (PlainExpansion, "H"),
            ]
        );
        similar_asserts::assert_eq!(
            actual: forms_and_texts("printenv 'NAME' \\NAME"),
            expected: [
                (OtherForm, "printenv"),
                (OtherForm, "NAME"),
                (OtherForm, "NAME"),
            ]
        );
    }

    #[test]
    fn a_comment_runs_from_a_hash_sign_that_starts_a_word_to_the_end_of_its_line() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(indoc! {r##"
                # $A
                echo $B # $C
                echo a#$D "# $E"
            "##}),
            expected: [
                (OtherForm, "echo"),
                (PlainExpansion, "B"),
                (OtherForm, "echo"),
                (OtherForm, "a"),
                (PlainExpansion, "D"),
                (PlainExpansion, "E"),
            ]
        );
    }

    #[test]
    fn a_shift_in_arithmetic_starts_no_here_document() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(indoc! {r#"
                echo $((1 << $NAME))
                (( COUNT <<= 2 ))
                echo "$AFTER"
            "#}),
            expected: [
                (OtherForm, "echo"),
                (PlainExpansion, "NAME"),
                (OtherForm, "COUNT"),
                (OtherForm, "echo"),
                (PlainExpansion, "AFTER"),
            ]
        );
    }

    #[test]
    fn an_escaped_quote_inside_a_double_quoted_delimiter_belongs_to_the_delimiter() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(concat!(
                "cat <<\"E\\\"OF\"\n",
                "$BODY\n",
                "E\"OF\n",
                "echo \"$NAME\"\n",
            )),
            expected: [
                (OtherForm, "cat"),
                (OtherForm, "echo"),
                (PlainExpansion, "NAME"),
            ]
        );
    }

    #[test]
    fn a_hash_sign_inside_a_parameter_expansion_starts_no_comment() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(indoc! {r##"
                echo ${OTHER:- #$NAME} "${A:-"#$B"}"; echo $AFTER # $COMMENTED
            "##}),
            expected: [
                (OtherForm, "echo"),
                (PlainExpansion, "OTHER"),
                (PlainExpansion, "NAME"),
                (PlainExpansion, "A"),
                (PlainExpansion, "B"),
                (OtherForm, "echo"),
                (PlainExpansion, "AFTER"),
            ]
        );
    }

    #[test]
    fn a_parameter_expansion_ends_at_its_own_closing_brace() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(r"echo ${A:-'}'} ${B:-${C}x} ${D:-\}} $E $(( $F"),
            expected: [
                (OtherForm, "echo"),
                (PlainExpansion, "A"),
                (PlainExpansion, "B"),
                (PlainExpansion, "C"),
                (OtherForm, "x"),
                (PlainExpansion, "D"),
                (PlainExpansion, "E"),
                (PlainExpansion, "F"),
            ]
        );
    }

    #[test]
    fn a_here_document_body_expands_unless_its_delimiter_is_quoted() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(concat!(
                "cat <<EOF\n",
                "It's $A\n",
                "EOF\n",
                "cat <<'EOF'\n",
                "$B\n",
                "EOF\n",
                "cat <<-\"END\" <<MORE # $C\n",
                "\t$D\n",
                "\tEND\n",
                "$E # $F\n",
                "MORE\n",
                "echo $G\n",
            )),
            expected: [
                (OtherForm, "cat"),
                (OtherForm, "It"),
                (OtherForm, "s"),
                (PlainExpansion, "A"),
                (OtherForm, "cat"),
                (OtherForm, "cat"),
                (PlainExpansion, "E"),
                (PlainExpansion, "F"),
                (OtherForm, "echo"),
                (PlainExpansion, "G"),
            ]
        );
        similar_asserts::assert_eq!(
            actual: forms_and_texts(concat!(
                "cat <<\\EOF\n",
                "$A\n",
                "EOF\n",
                "cat << EOF\n",
                "$B",
            )),
            expected: [
                (OtherForm, "cat"),
                (OtherForm, "cat"),
                (PlainExpansion, "B"),
            ]
        );
    }

    #[test]
    fn a_here_string_operator_starts_no_here_document() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(indoc! {r#"
                cat <<< "$NAME"
                echo "$NAME"
            "#}),
            expected: [
                (OtherForm, "cat"),
                (PlainExpansion, "NAME"),
                (OtherForm, "echo"),
                (PlainExpansion, "NAME"),
            ]
        );
    }

    #[test]
    fn a_command_substitution_has_quotes_of_its_own() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(r#"echo "$(echo "it's $NAME")" '$(echo $QUOTED)' $((1 + $N)) $B"#),
            expected: [
                (OtherForm, "echo"),
                (OtherForm, "echo"),
                (OtherForm, "it"),
                (OtherForm, "s"),
                (PlainExpansion, "NAME"),
                (OtherForm, "echo"),
                (PlainExpansion, "N"),
                (PlainExpansion, "B"),
            ]
        );
    }

    #[test]
    fn a_hash_sign_after_an_escaped_space_is_part_of_the_word() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(concat!(
                "echo foo\\ #$NAME\n",
                "echo bar\\\\ # $COMMENTED\n",
            )),
            expected: [
                (OtherForm, "echo"),
                (OtherForm, "foo"),
                (PlainExpansion, "NAME"),
                (OtherForm, "echo"),
                (OtherForm, "bar"),
            ]
        );
    }

    #[test]
    fn a_line_continuation_keeps_the_word_start_before_it() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(concat!(
                "echo \\\n",
                "# $COMMENTED\n",
                "echo a\\\n",
                "#$JOINED\n",
            )),
            expected: [
                (OtherForm, "echo"),
                (OtherForm, "echo"),
                (OtherForm, "a"),
                (PlainExpansion, "JOINED"),
            ]
        );
    }

    #[test]
    fn a_case_pattern_inside_a_command_substitution_leaves_the_substitution_open() {
        let script = indoc! {r#"
            echo "$(case 'x"' in x*) printf '%s' '$HEAD_REF';; esac)"
            echo "$(case y in (y) echo;; esac) $BASE_REF"
        "#};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(script)
                .into_iter()
                .filter(|(form, _)| *form == ShellVariableMentionForm::PlainExpansion)
                .collect::<Vec<_>>(),
            expected: [(ShellVariableMentionForm::PlainExpansion, "BASE_REF")]
        );
    }
}
