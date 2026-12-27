use actionlint_diagnostics::source_text::Span;

use crate::scalar_source_map::DecodedScalarBuilder;
use crate::scalar_source_map::ScalarSourceSegmentOrigin;
use crate::scanner::ScanPosition;
use crate::scanner::Scanner;
use crate::scanner::is_blank;
use crate::scanner::is_blank_or_line_break_or_end;
use crate::scanner::is_flow_indicator;
use crate::scanner::is_line_break;
use crate::syntax_problems::ScalarQuote as Quote;
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::ScalarStyle;
use crate::tokens::ScalarToken;
use crate::tokens::TokenKind;

#[derive(Debug, Clone, Copy)]
struct PendingSeparation {
    start: usize,
    line_breaks: usize,
    after_escaped_line_break: bool,
}

impl PendingSeparation {
    fn starting_at(start: usize) -> Self {
        Self {
            start,
            line_breaks: 0,
            after_escaped_line_break: false,
        }
    }

    fn crossed_line(self) -> bool {
        self.line_breaks > 0 || self.after_escaped_line_break
    }

    fn flush(self, scanner_text: &str, end: usize, builder: &mut DecodedScalarBuilder) {
        if !self.crossed_line() {
            builder.push_copied(
                scanner_text.get(self.start..end).unwrap_or_default(),
                self.start,
            );
            return;
        }
        let decoded = if self.after_escaped_line_break {
            "\n".repeat(self.line_breaks)
        } else if self.line_breaks == 1 {
            " ".to_owned()
        } else {
            "\n".repeat(self.line_breaks - 1)
        };
        builder.push_replaced(
            &decoded,
            self.start..end,
            ScalarSourceSegmentOrigin::LineBreaks,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuotedContinuation {
    Indented,
    NotIndented,
    AtDocumentMarker,
}

struct QuotedScalarCheckpoint {
    position: ScanPosition,
    builder: DecodedScalarBuilder,
    content_end: usize,
    problem_count: usize,
}

impl Scanner<'_> {
    fn flush_separation(
        &self,
        separation: &mut Option<PendingSeparation>,
        builder: &mut DecodedScalarBuilder,
    ) {
        if let Some(pending) = separation.take() {
            pending.flush(self.text, self.position, builder);
        }
    }

    fn copy_current_character(&mut self, builder: &mut DecodedScalarBuilder) {
        let start = self.position;
        self.advance();
        builder.push_copied(self.slice(start, self.position), start);
    }

    pub(super) fn fetch_plain_scalar(&mut self, first_character_is_forced: bool) {
        self.save_simple_key();
        self.simple_key_allowed = false;
        let start = self.position;
        let mut builder = DecodedScalarBuilder::new(start);
        let mut separation: Option<PendingSeparation> = None;
        let mut end = start;
        let mut forced = first_character_is_forced;
        let mut trailing_separation_crossed_line = false;
        let minimum_continuation_column = self.indent.map_or(0, |indent| indent + 1);
        loop {
            if self.at_any_document_marker() || (self.current() == Some('#') && !forced) {
                break;
            }
            while let Some(character) = self.current() {
                if is_blank(Some(character)) || is_line_break(Some(character)) {
                    break;
                }
                if !forced && self.plain_scalar_ends_at(character) {
                    break;
                }
                forced = false;
                self.flush_separation(&mut separation, &mut builder);
                trailing_separation_crossed_line = false;
                self.copy_current_character(&mut builder);
                end = self.position;
            }
            if !(is_blank(self.current()) || is_line_break(self.current())) {
                break;
            }
            let mut pending = PendingSeparation::starting_at(self.position);
            let mut tab_reported = false;
            while is_blank(self.current()) || is_line_break(self.current()) {
                if is_line_break(self.current()) {
                    pending.line_breaks += 1;
                } else if self.current() == Some('\t')
                    && pending.line_breaks > 0
                    && self.column < minimum_continuation_column
                    && !tab_reported
                {
                    // YamlDotNet 5.3.0 rejects a tab before the indentation of a plain scalar
                    // line.
                    //
                    // - [`Scanner.cs`, lines 1930 to 1933][plain-scalar-tab]
                    //
                    // [plain-scalar-tab]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1930-L1933
                    self.report(
                        YamlSyntaxProblemKind::TabInIndentation,
                        Span::between_offsets_saturating(self.position, self.position + 1),
                    );
                    tab_reported = true;
                }
                self.advance();
            }
            trailing_separation_crossed_line = pending.crossed_line();
            if pending.crossed_line() {
                if self.current().is_none()
                    || (!self.in_flow_context() && self.indent >= Some(self.column))
                {
                    break;
                }
                self.report_flow_content_line_not_indented();
            }
            separation = Some(pending);
        }
        self.simple_key_allowed = trailing_separation_crossed_line;
        let (value, source_map) = builder.finish();
        self.push_token(
            TokenKind::Scalar(ScalarToken {
                style: ScalarStyle::Plain,
                value,
                source_map,
            }),
            Span::between_offsets_saturating(start, end),
        );
    }

    fn plain_scalar_ends_at(&mut self, character: char) -> bool {
        let next = self.peek_character(1);
        if !self.in_flow_context() {
            return character == ':' && is_blank_or_line_break_or_end(next);
        }
        if character == ':' && !is_blank_or_line_break_or_end(next) {
            // YamlDotNet 5.3.0 rejects `U+003A` without a following space in a flow plain scalar.
            //
            // - [`Scanner.cs`, lines 1859 to 1862][flow-plain-colon]
            //
            // [flow-plain-colon]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1859-L1862
            self.report(
                YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
                Span::between_offsets_saturating(self.position, self.position + 1),
            );
            return is_flow_indicator(next);
        }
        matches!(character, ',' | ':' | '?' | '[' | ']' | '{' | '}')
    }

    pub(super) fn fetch_quoted_scalar(&mut self) {
        self.save_simple_key();
        self.simple_key_allowed = false;
        let quote = if self.current() == Some('"') {
            Quote::Double
        } else {
            Quote::Single
        };
        let quote_character = match quote {
            Quote::Single => '\'',
            Quote::Double => '"',
        };
        let start = self.position;
        self.advance();
        let mut builder = DecodedScalarBuilder::new(self.position);
        let mut separation: Option<PendingSeparation> = None;
        let mut content_end = self.position;
        let mut first_unindented_line: Option<QuotedScalarCheckpoint> = None;
        let terminated = loop {
            let current = self.current();
            let continuation = match current {
                Some(' ' | '\t' | '\n' | '\r') | None => QuotedContinuation::Indented,
                Some(_) => self.quoted_continuation(separation),
            };
            match continuation {
                QuotedContinuation::AtDocumentMarker => break false,
                QuotedContinuation::NotIndented => {
                    if first_unindented_line.is_none() {
                        first_unindented_line = Some(QuotedScalarCheckpoint {
                            position: self.scan_position(),
                            builder: builder.clone(),
                            content_end,
                            problem_count: self.problems.len(),
                        });
                    }
                    let length = current.map_or(0, char::len_utf8);
                    self.report(
                        YamlSyntaxProblemKind::FlowContentLineNotIndented,
                        Span::between_offsets_saturating(self.position, self.position + length),
                    );
                }
                QuotedContinuation::Indented => {}
            }
            match current {
                None => break false,
                Some(character) if character == quote_character => {
                    if quote == Quote::Single && self.peek_character(1) == Some('\'') {
                        self.flush_separation(&mut separation, &mut builder);
                        let escape_start = self.position;
                        self.advance();
                        self.advance();
                        builder.push_replaced(
                            "'",
                            escape_start..self.position,
                            ScalarSourceSegmentOrigin::EscapeSequence,
                        );
                        content_end = self.position;
                        continue;
                    }
                    self.flush_separation(&mut separation, &mut builder);
                    self.advance();
                    content_end = self.position;
                    break true;
                }
                Some(' ' | '\t') => {
                    separation.get_or_insert(PendingSeparation::starting_at(self.position));
                    self.advance();
                }
                Some('\n' | '\r') => {
                    let pending =
                        separation.get_or_insert(PendingSeparation::starting_at(self.position));
                    pending.line_breaks += 1;
                    self.advance();
                }
                Some('\\') if quote == Quote::Double && is_line_break(self.peek_character(1)) => {
                    self.flush_separation(&mut separation, &mut builder);
                    separation = Some(PendingSeparation {
                        start: self.position,
                        line_breaks: 0,
                        after_escaped_line_break: true,
                    });
                    self.advance();
                    self.advance();
                }
                Some(_) => {
                    self.flush_separation(&mut separation, &mut builder);
                    if current == Some('\\') && quote == Quote::Double {
                        self.scan_escape_sequence(&mut builder);
                    } else {
                        self.copy_current_character(&mut builder);
                    }
                    content_end = self.position;
                }
            }
        };
        if !terminated && let Some(checkpoint) = first_unindented_line {
            self.restore_scan_position(checkpoint.position);
            self.problems.truncate(checkpoint.problem_count);
            builder = checkpoint.builder;
            content_end = checkpoint.content_end;
        }
        self.simple_key_allowed =
            !self.in_flow_context() && self.only_whitespace_since_line_start();
        if !terminated {
            self.report(
                YamlSyntaxProblemKind::UnterminatedQuotedScalar,
                Span::between_offsets_saturating(start, start + 1),
            );
        }
        if terminated
            && self
                .current()
                .is_some_and(continues_the_text_of_a_closed_scalar)
        {
            let line_end = self
                .text
                .get(self.position..)
                .and_then(|rest| rest.find(['\n', '\r']))
                .map_or(self.text.len(), |offset| self.position + offset);
            self.report(
                YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText {
                    quote,
                    misread_text: Span::between_offsets_saturating(start, line_end),
                },
                Span::between_offsets_saturating(content_end - 1, content_end),
            );
        }
        let (value, source_map) = builder.finish();
        let style = match quote {
            Quote::Single => ScalarStyle::SingleQuoted,
            Quote::Double => ScalarStyle::DoubleQuoted,
        };
        self.push_token(
            TokenKind::Scalar(ScalarToken {
                style,
                value,
                source_map,
            }),
            Span::between_offsets_saturating(start, content_end),
        );
    }

    fn quoted_continuation(&self, separation: Option<PendingSeparation>) -> QuotedContinuation {
        let starts_a_continuation_line = separation.is_some_and(PendingSeparation::crossed_line)
            && self.only_whitespace_since_line_start();
        if !starts_a_continuation_line {
            QuotedContinuation::Indented
        } else if self.at_any_document_marker() {
            QuotedContinuation::AtDocumentMarker
        } else if self.continuation_line_is_not_indented() {
            QuotedContinuation::NotIndented
        } else {
            QuotedContinuation::Indented
        }
    }

    fn scan_escape_sequence(&mut self, builder: &mut DecodedScalarBuilder) {
        let start = self.position;
        self.advance();
        let simple = match self.current() {
            Some('0') => Some("\0"),
            Some('a') => Some("\u{7}"),
            Some('b') => Some("\u{8}"),
            Some('t' | '\t') => Some("\t"),
            Some('n') => Some("\n"),
            Some('v') => Some("\u{B}"),
            Some('f') => Some("\u{C}"),
            Some('r') => Some("\r"),
            Some('e') => Some("\u{1B}"),
            Some(' ') => Some(" "),
            Some('"') => Some("\""),
            Some('\'') => Some("'"),
            Some('\\') => Some("\\"),
            Some('N') => Some("\u{85}"),
            Some('_') => Some("\u{A0}"),
            Some('L') => Some("\u{2028}"),
            Some('P') => Some("\u{2029}"),
            _ => None,
        };
        if let Some(decoded) = simple {
            if decoded == "'" {
                // YamlDotNet 5.3.0 decodes the escape sequence `\'` that YAML 1.2 lacks.
                //
                // - [`Scanner.cs`, line 54][single-quote-escape]
                //
                // [single-quote-escape]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L54
                self.report(
                    YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar,
                    Span::between_offsets_saturating(start, self.position + 1),
                );
            }
            self.advance();
            builder.push_replaced(
                decoded,
                start..self.position,
                ScalarSourceSegmentOrigin::EscapeSequence,
            );
            return;
        }
        let width = match self.current() {
            Some('x') => 2,
            Some('u') => 4,
            Some('U') => 8,
            _ => 0,
        };
        self.advance();
        let digits_start = self.position;
        for _ in 0..width {
            if !self
                .current()
                .is_some_and(|character| character.is_ascii_hexdigit())
            {
                break;
            }
            self.advance();
        }
        let digits = self.slice(digits_start, self.position);
        let decoded = (width > 0 && digits.len() == width)
            .then(|| u32::from_str_radix(digits, 16).ok())
            .flatten()
            .and_then(char::from_u32);
        match decoded {
            Some(character) => builder.push_replaced(
                character.encode_utf8(&mut [0; 4]),
                start..self.position,
                ScalarSourceSegmentOrigin::EscapeSequence,
            ),
            None => {
                let sequence = self.slice(start, self.position);
                builder.push_copied(sequence, start);
                self.report(
                    YamlSyntaxProblemKind::InvalidEscape {
                        sequence: sequence.to_owned(),
                    },
                    Span::between_offsets_saturating(start, self.position),
                );
            }
        }
    }
}

/// After a closing quote, YAML reads only a separator, `:`, `,`, `]`, `}` or `#` on the same
/// line.
fn continues_the_text_of_a_closed_scalar(character: char) -> bool {
    !matches!(
        character,
        ' ' | '\t' | '\n' | '\r' | ':' | ',' | ']' | '}' | '#'
    )
}
