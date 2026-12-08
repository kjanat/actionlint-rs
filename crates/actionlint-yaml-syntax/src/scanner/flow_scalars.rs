use crate::positions::span_between;
use crate::scalar_source_map::{DecodedScalarBuilder, ScalarSourceSegmentOrigin};
use crate::scanner::{
    Scanner, is_blank, is_blank_or_line_break_or_end, is_flow_indicator, is_line_break,
};
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::ScalarStyle;
use crate::tokens::{ScalarToken, TokenKind};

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
enum Quote {
    Single,
    Double,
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
        let mut last_separation_crossed_line = false;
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
                self.copy_current_character(&mut builder);
                end = self.position;
            }
            if !(is_blank(self.current()) || is_line_break(self.current())) {
                break;
            }
            let mut pending = PendingSeparation::starting_at(self.position);
            while is_blank(self.current()) || is_line_break(self.current()) {
                if is_line_break(self.current()) {
                    pending.line_breaks += 1;
                }
                self.advance();
            }
            last_separation_crossed_line = pending.crossed_line();
            if pending.crossed_line() && !self.plain_scalar_continues_on_this_line() {
                break;
            }
            separation = Some(pending);
        }
        self.simple_key_allowed = last_separation_crossed_line;
        let (value, source_map) = builder.finish();
        self.push_token(
            TokenKind::Scalar(ScalarToken {
                style: ScalarStyle::Plain,
                value,
                source_map,
            }),
            span_between(start, end),
        );
    }

    fn plain_scalar_ends_at(&self, character: char) -> bool {
        let next = self.peek_character(1);
        let in_flow = self.in_flow_context();
        (character == ':'
            && (is_blank_or_line_break_or_end(next) || (in_flow && is_flow_indicator(next))))
            || (in_flow && is_flow_indicator(Some(character)))
    }

    fn plain_scalar_continues_on_this_line(&self) -> bool {
        self.current().is_some() && self.indent < Some(self.column)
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
        let terminated = loop {
            let current = self.current();
            match current {
                None => break false,
                Some(character) if character == quote_character => {
                    if quote == Quote::Single && self.peek_character(1) == Some('\'') {
                        if self.quoted_continuation_is_misplaced(separation) {
                            break false;
                        }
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
                    if self.quoted_continuation_is_misplaced(separation) {
                        break false;
                    }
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
                    if self.quoted_continuation_is_misplaced(separation) {
                        break false;
                    }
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
        self.simple_key_allowed =
            !self.in_flow_context() && self.only_whitespace_since_line_start();
        if !terminated {
            self.report(
                YamlSyntaxProblemKind::UnterminatedQuotedScalar,
                span_between(start, start + 1),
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
            span_between(start, content_end),
        );
        self.adjacent_value_allowed = true;
    }

    fn quoted_continuation_is_misplaced(&self, separation: Option<PendingSeparation>) -> bool {
        separation.is_some_and(PendingSeparation::crossed_line)
            && self.only_whitespace_since_line_start()
            && (self.at_any_document_marker() || self.indent >= Some(self.column))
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
            Some('/') => Some("/"),
            Some('\\') => Some("\\"),
            Some('N') => Some("\u{85}"),
            Some('_') => Some("\u{A0}"),
            Some('L') => Some("\u{2028}"),
            Some('P') => Some("\u{2029}"),
            _ => None,
        };
        if let Some(decoded) = simple {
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
                    span_between(start, self.position),
                );
            }
        }
    }
}
