use std::ops::Range;

use actionlint_expression_syntax::scan_template_expressions;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShellVariableMentionForm {
    PlainExpansion,
    Assignment,
    OtherForm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellVariableMention {
    pub(crate) name: String,
    pub(crate) byte_range: Range<usize>,
    pub(crate) form: ShellVariableMentionForm,
}

pub(crate) fn shell_variable_mentions_by_text(script: &str) -> Vec<ShellVariableMention> {
    let mut scanner = ShellScriptTextScanner {
        script,
        bytes: script.as_bytes(),
        template_expression_ranges: template_expression_ranges(script),
        mentions: Vec::new(),
    };
    scanner.scan_range(0, script.len(), QuotingContext::Unquoted);
    scanner.mentions
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuotingContext {
    Unquoted,
    DoubleQuoted,
    SingleQuoted,
    AnsiCQuoted,
    ExpandingHereDocumentBody,
    LiteralHereDocumentBody,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingHereDocument {
    delimiter: Vec<u8>,
    strips_leading_tabs: bool,
    body_context: QuotingContext,
}

struct ShellScriptTextScanner<'script> {
    script: &'script str,
    bytes: &'script [u8],
    template_expression_ranges: Vec<Range<usize>>,
    mentions: Vec<ShellVariableMention>,
}

impl ShellScriptTextScanner<'_> {
    fn scan_range(&mut self, start: usize, end: usize, initial_context: QuotingContext) {
        let mut context = initial_context;
        let mut pending_here_documents: Vec<PendingHereDocument> = Vec::new();
        let mut index = start;
        while index < end {
            if let Some(template) = self
                .template_expression_ranges
                .iter()
                .find(|template| template.start == index)
            {
                index = template.end;
                continue;
            }
            let byte = self.bytes[index];
            let next_byte = self.bytes.get(index + 1).copied();
            index = match (context, byte) {
                (QuotingContext::Unquoted, b'\n') if !pending_here_documents.is_empty() => self
                    .scan_here_document_bodies(
                        index + 1,
                        end,
                        std::mem::take(&mut pending_here_documents),
                    ),
                (
                    QuotingContext::Unquoted
                    | QuotingContext::DoubleQuoted
                    | QuotingContext::ExpandingHereDocumentBody,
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
                (QuotingContext::Unquoted, b'#') if self.starts_a_word(index) => self.bytes
                    [index..end]
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(end, |offset| index + offset),
                (QuotingContext::Unquoted, b'<')
                    if self.bytes[index..end].starts_with(b"<<")
                        && !self.bytes[index..end].starts_with(b"<<<") =>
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
                    | QuotingContext::ExpandingHereDocumentBody,
                    b'$',
                ) => self.index_after_parameter_expansion(index),
                (
                    QuotingContext::SingleQuoted
                    | QuotingContext::AnsiCQuoted
                    | QuotingContext::LiteralHereDocumentBody,
                    b'$',
                ) => self.index_after_literal_dollar_text(index),
                (_, byte) if is_identifier_byte(byte) => {
                    self.index_after_word(index, context == QuotingContext::Unquoted)
                }
                _ => index + 1,
            };
        }
    }

    fn mention(&mut self, name_range: Range<usize>, form: ShellVariableMentionForm) {
        self.mentions.push(ShellVariableMention {
            name: self.script[name_range.clone()].to_owned(),
            byte_range: name_range,
            form,
        });
    }

    fn starts_a_word(&self, index: usize) -> bool {
        index == 0
            || matches!(
                self.bytes[index - 1],
                b' ' | b'\t' | b'\n' | b'\r' | b';' | b'&' | b'|' | b'(' | b'`'
            )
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

    fn index_after_parameter_expansion(&mut self, dollar: usize) -> usize {
        match self.bytes.get(dollar + 1) {
            Some(b'$') => dollar + 2,
            Some(b'{') => {
                let after_brace = dollar + 2;
                let prefix = self.bytes.get(after_brace).copied();
                let name_start = after_brace + usize::from(matches!(prefix, Some(b'#' | b'!')));
                let Some(name_end) = identifier_end(self.bytes, name_start) else {
                    return after_brace;
                };
                let lists_names_with_this_prefix =
                    prefix == Some(b'!') && matches!(self.bytes.get(name_end), Some(b'*' | b'@'));
                self.mention(
                    name_start..name_end,
                    if lists_names_with_this_prefix {
                        ShellVariableMentionForm::OtherForm
                    } else {
                        ShellVariableMentionForm::PlainExpansion
                    },
                );
                name_end
            }
            Some(_) => match identifier_end(self.bytes, dollar + 1) {
                Some(name_end) => {
                    self.mention(
                        dollar + 1..name_end,
                        ShellVariableMentionForm::PlainExpansion,
                    );
                    name_end
                }
                None => dollar + 1,
            },
            None => dollar + 1,
        }
    }

    fn index_after_word(&mut self, start: usize, may_assign: bool) -> usize {
        let end = start
            + self.bytes[start..]
                .iter()
                .take_while(|byte| is_identifier_byte(**byte))
                .count();
        if !self.bytes[start].is_ascii_digit() {
            let rest = &self.bytes[end..];
            let assigns = may_assign
                && self.starts_a_word(start)
                && (rest.starts_with(b"=") || rest.starts_with(b"+="));
            self.mention(
                start..end,
                if assigns {
                    ShellVariableMentionForm::Assignment
                } else {
                    ShellVariableMentionForm::OtherForm
                },
            );
        }
        end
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
                quote @ (b'\'' | b'"') => {
                    quoted = true;
                    let closing = self.bytes[index + 1..end]
                        .iter()
                        .position(|byte| *byte == quote)
                        .map_or(end, |offset| index + 1 + offset);
                    delimiter.extend_from_slice(&self.bytes[index + 1..closing]);
                    index = (closing + 1).min(end);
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
        if delimiter.is_empty() {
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
                let line_end = self.bytes[position..end]
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(end, |offset| position + offset);
                let mut line = &self.bytes[position..line_end];
                if here_document.strips_leading_tabs {
                    while let [b'\t', rest @ ..] = line {
                        line = rest;
                    }
                }
                if line == here_document.delimiter.as_slice() {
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

fn template_expression_ranges(script: &str) -> Vec<Range<usize>> {
    let scan = scan_template_expressions(script);
    let mut ranges: Vec<Range<usize>> = scan
        .terminated_expressions
        .iter()
        .map(|location| {
            location.delimited_span.start().to_usize()..location.delimited_span.end().to_usize()
        })
        .collect();
    if let Some(unterminated) = scan.unterminated_expression {
        ranges.push(unterminated.opening_delimiter_span.start().to_usize()..script.len());
    }
    ranges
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

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn forms_and_texts(script: &str) -> Vec<(ShellVariableMentionForm, &str)> {
        shell_variable_mentions_by_text(script)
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
}
