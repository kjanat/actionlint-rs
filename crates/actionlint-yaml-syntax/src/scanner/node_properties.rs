use crate::positions::span_between;
use crate::scanner::{
    Scanner, is_blank, is_blank_or_line_break_or_end, is_flow_indicator, is_line_break,
};
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::{DirectiveKind, TagNotation};
use crate::tokens::TokenKind;

fn is_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '-'
}

fn is_uri_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || "-%#;/?:@&=+$,_.!~*'()[]".contains(character)
}

fn is_tag_character(character: char) -> bool {
    is_uri_character(character) && !matches!(character, '!' | ',' | '[' | ']' | '{' | '}')
}

fn is_tag_handle(handle: &str) -> bool {
    handle == "!"
        || handle == "!!"
        || (handle.len() > 2
            && handle.starts_with('!')
            && handle.ends_with('!')
            && handle
                .get(1..handle.len() - 1)
                .is_some_and(|word| word.chars().all(is_word_character)))
}

impl Scanner<'_> {
    pub(super) fn fetch_alias(&mut self) {
        self.fetch_anchor_or_alias(true);
    }

    pub(super) fn fetch_anchor(&mut self) {
        self.fetch_anchor_or_alias(false);
    }

    fn fetch_anchor_or_alias(&mut self, alias: bool) {
        self.save_simple_key();
        self.simple_key_allowed = false;
        let start = self.position;
        self.advance();
        let name_start = self.position;
        while !is_blank_or_line_break_or_end(self.current()) && !is_flow_indicator(self.current()) {
            self.advance();
        }
        let name = self.slice(name_start, self.position).to_owned();
        let span = span_between(start, self.position);
        match (name.is_empty(), alias) {
            (true, true) => self.report(YamlSyntaxProblemKind::EmptyAliasName, span),
            (true, false) => self.report(YamlSyntaxProblemKind::EmptyAnchorName, span),
            (false, true) => self.push_token(TokenKind::Alias(name), span),
            (false, false) => self.push_token(TokenKind::Anchor(name), span),
        }
    }

    pub(super) fn fetch_tag(&mut self) {
        self.save_simple_key();
        self.simple_key_allowed = false;
        let start = self.position;
        self.advance();
        let notation = if self.current() == Some('<') {
            self.scan_verbatim_tag(start)
        } else {
            self.scan_shorthand_tag(start)
        };
        if !(is_blank_or_line_break_or_end(self.current())
            || (self.in_flow_context() && is_flow_indicator(self.current())))
        {
            let invalid_start = self.position;
            while !is_blank_or_line_break_or_end(self.current())
                && !is_flow_indicator(self.current())
            {
                self.advance();
            }
            self.report(
                YamlSyntaxProblemKind::InvalidTag,
                span_between(invalid_start, self.position),
            );
        }
        self.push_token(TokenKind::Tag(notation), span_between(start, self.position));
    }

    fn scan_verbatim_tag(&mut self, start: usize) -> TagNotation {
        self.advance();
        let uri_start = self.position;
        while self
            .current()
            .is_some_and(|character| character != '>' && is_uri_character(character))
        {
            self.advance();
        }
        let uri = self.slice(uri_start, self.position).to_owned();
        if self.current() == Some('>') {
            self.advance();
            if uri.is_empty() {
                self.report(
                    YamlSyntaxProblemKind::InvalidTag,
                    span_between(start, self.position),
                );
            }
        } else {
            self.report(
                YamlSyntaxProblemKind::UnterminatedVerbatimTag,
                span_between(start, self.position),
            );
        }
        TagNotation::Verbatim { uri }
    }

    fn scan_shorthand_tag(&mut self, start: usize) -> TagNotation {
        let word_start = self.position;
        while self.current().is_some_and(is_word_character) {
            self.advance();
        }
        let suffix_start = if self.current() == Some('!') {
            self.advance();
            self.position
        } else {
            word_start
        };
        let handle = self.slice(start, suffix_start).to_owned();
        while self.current().is_some_and(is_tag_character) {
            self.advance();
        }
        let suffix = self.slice(suffix_start, self.position).to_owned();
        if suffix.is_empty() && handle == "!" {
            return TagNotation::NonSpecific;
        }
        if suffix.is_empty() {
            self.report(
                YamlSyntaxProblemKind::InvalidTag,
                span_between(start, self.position),
            );
        }
        TagNotation::Shorthand { handle, suffix }
    }

    pub(super) fn fetch_directive(&mut self) {
        self.close_all_flow_collections();
        self.unroll_indent(None);
        self.remove_simple_key();
        self.simple_key_allowed = false;
        let start = self.position;
        self.advance();
        let name = self.scan_directive_word().to_owned();
        let kind = match name.as_str() {
            "YAML" => self.scan_yaml_version_parameters(),
            "TAG" => self.scan_tag_directive_parameters(),
            "" => None,
            _ => {
                while !is_line_break(self.current())
                    && self.current().is_some()
                    && !self.at_directive_comment()
                {
                    self.advance();
                }
                Some(DirectiveKind::Reserved { name })
            }
        };
        let end = self.position;
        while is_blank(self.current()) {
            self.advance();
        }
        let line_is_finished = is_line_break(self.current())
            || self.current().is_none()
            || self.at_directive_comment();
        match kind {
            Some(kind) if line_is_finished => {
                self.push_token(TokenKind::Directive(kind), span_between(start, end))
            }
            _ => {
                while !is_line_break(self.current()) && self.current().is_some() {
                    self.advance();
                }
                self.report(
                    YamlSyntaxProblemKind::InvalidDirective,
                    span_between(start, self.position),
                );
            }
        }
    }

    fn at_directive_comment(&self) -> bool {
        self.current() == Some('#') && self.comment_can_start_here()
    }

    fn scan_directive_word(&mut self) -> &str {
        let start = self.position;
        while !is_blank_or_line_break_or_end(self.current()) {
            self.advance();
        }
        self.slice(start, self.position)
    }

    fn skip_directive_separation(&mut self) -> bool {
        let separated = is_blank(self.current());
        while is_blank(self.current()) {
            self.advance();
        }
        separated
    }

    fn scan_yaml_version_parameters(&mut self) -> Option<DirectiveKind> {
        if !self.skip_directive_separation() {
            return None;
        }
        let version = self.scan_directive_word().to_owned();
        let (major, minor) = version.split_once('.')?;
        let all_digits = |text: &str| {
            !text.is_empty() && text.chars().all(|character| character.is_ascii_digit())
        };
        if !all_digits(major) || !all_digits(minor) {
            return None;
        }
        Some(DirectiveKind::YamlVersion {
            major: major.parse().ok()?,
            minor: minor.parse().ok()?,
        })
    }

    fn scan_tag_directive_parameters(&mut self) -> Option<DirectiveKind> {
        if !self.skip_directive_separation() {
            return None;
        }
        let handle = self.scan_directive_word().to_owned();
        if !is_tag_handle(&handle) || !self.skip_directive_separation() {
            return None;
        }
        let prefix = self.scan_directive_word().to_owned();
        if prefix.is_empty() {
            return None;
        }
        Some(DirectiveKind::TagHandle { handle, prefix })
    }
}
