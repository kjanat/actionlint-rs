mod block_scalars;
mod flow_scalars;
mod node_properties;

use std::collections::VecDeque;

use actionlint_diagnostics::source_text::Span;

use crate::comments::Comment;
use crate::comments::CommentPlacement;
use crate::positions::empty_span_at;
use crate::positions::one_based_line;
use crate::syntax_problems::YamlSyntaxProblem;
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::tokens::Token;
use crate::tokens::TokenKind;

const MAXIMUM_IMPLICIT_KEY_LENGTH: usize = 1024;

#[derive(Debug, Clone, Copy, Default)]
struct SimpleKey {
    possible: bool,
    required: bool,
    token_number: usize,
    position: usize,
    utf16_position: usize,
    line: usize,
    column: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ScanPosition {
    position: usize,
    utf16_position: usize,
    line: usize,
    column: usize,
    line_start: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlowCollectionKind {
    Sequence,
    Mapping,
}

impl FlowCollectionKind {
    fn closing_character(self) -> char {
        match self {
            Self::Sequence => ']',
            Self::Mapping => '}',
        }
    }

    fn end_token(self) -> TokenKind {
        match self {
            Self::Sequence => TokenKind::FlowSequenceEnd,
            Self::Mapping => TokenKind::FlowMappingEnd,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct OpenFlowCollection {
    kind: FlowCollectionKind,
    opening: Span,
}

pub(crate) struct Scanner<'text> {
    text: &'text str,
    position: usize,
    utf16_position: usize,
    line: usize,
    column: usize,
    line_start: usize,
    tokens: VecDeque<Token>,
    tokens_taken: usize,
    stream_start_produced: bool,
    stream_end_produced: bool,
    indent: Option<usize>,
    indents: Vec<Option<usize>>,
    simple_key_allowed: bool,
    simple_keys: Vec<SimpleKey>,
    maximum_tracked_flow_depth: usize,
    open_flow_collections: Vec<OpenFlowCollection>,
    end_of_stream: Token,
    pub(crate) problems: Vec<YamlSyntaxProblem>,
    pub(crate) comments: Vec<Comment>,
    pub(crate) byte_order_mark: Option<Span>,
}

pub(crate) fn is_blank(character: Option<char>) -> bool {
    matches!(character, Some(' ' | '\t'))
}

pub(crate) fn is_line_break(character: Option<char>) -> bool {
    matches!(character, Some('\n' | '\r'))
}

pub(crate) fn is_blank_or_line_break_or_end(character: Option<char>) -> bool {
    character.is_none() || is_blank(character) || is_line_break(character)
}

pub(crate) fn is_flow_indicator(character: Option<char>) -> bool {
    matches!(character, Some(',' | '[' | ']' | '{' | '}'))
}

fn is_indicator(character: char) -> bool {
    "-?:,[]{}#&*!|>'\"%@`".contains(character)
}

impl<'text> Scanner<'text> {
    pub(crate) fn new(text: &'text str, maximum_tracked_flow_depth: usize) -> Self {
        Self {
            text,
            position: 0,
            utf16_position: 0,
            line: 0,
            column: 0,
            line_start: 0,
            tokens: VecDeque::new(),
            tokens_taken: 0,
            stream_start_produced: false,
            stream_end_produced: false,
            indent: None,
            indents: Vec::new(),
            simple_key_allowed: false,
            simple_keys: vec![SimpleKey::default()],
            maximum_tracked_flow_depth,
            open_flow_collections: Vec::new(),
            end_of_stream: Token {
                kind: TokenKind::StreamEnd,
                span: empty_span_at(text.len()),
            },
            problems: Vec::new(),
            comments: Vec::new(),
            byte_order_mark: None,
        }
    }

    pub(crate) fn peek_token(&mut self) -> &Token {
        self.fetch_more_tokens();
        self.tokens.front().unwrap_or(&self.end_of_stream)
    }

    pub(crate) fn next_token(&mut self) -> Token {
        self.fetch_more_tokens();
        match self
            .tokens
            .pop_front_if(|token| token.kind != TokenKind::StreamEnd)
        {
            Some(token) => {
                self.tokens_taken += 1;
                token
            }
            None => self.end_of_stream.clone(),
        }
    }

    pub(crate) fn put_back_token(&mut self, token: Token) {
        if token.kind != TokenKind::StreamEnd {
            self.tokens.push_front(token);
            self.tokens_taken = self.tokens_taken.saturating_sub(1);
        }
    }

    fn rest(&self) -> &'text str {
        self.text.get(self.position..).unwrap_or_default()
    }

    fn current(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn peek_character(&self, offset: usize) -> Option<char> {
        self.rest().chars().nth(offset)
    }

    fn advance(&mut self) {
        match self.current() {
            None => {}
            Some('\n') => self.start_new_line(1),
            Some('\r') => {
                let length = if self.rest().starts_with("\r\n") {
                    2
                } else {
                    1
                };
                self.start_new_line(length);
            }
            Some(character) => {
                self.position += character.len_utf8();
                self.utf16_position += character.len_utf16();
                self.column += 1;
            }
        }
    }

    fn start_new_line(&mut self, terminator_length: usize) {
        self.position += terminator_length;
        self.utf16_position += terminator_length;
        self.line += 1;
        self.column = 0;
        self.line_start = self.position;
    }

    pub(super) fn scan_position(&self) -> ScanPosition {
        ScanPosition {
            position: self.position,
            utf16_position: self.utf16_position,
            line: self.line,
            column: self.column,
            line_start: self.line_start,
        }
    }

    pub(super) fn restore_scan_position(&mut self, saved: ScanPosition) {
        self.position = saved.position;
        self.utf16_position = saved.utf16_position;
        self.line = saved.line;
        self.column = saved.column;
        self.line_start = saved.line_start;
    }

    fn slice(&self, start: usize, end: usize) -> &'text str {
        self.text.get(start..end).unwrap_or_default()
    }

    fn in_flow_context(&self) -> bool {
        !self.open_flow_collections.is_empty()
    }

    fn only_whitespace_since_line_start(&self) -> bool {
        self.slice(self.line_start, self.position)
            .chars()
            .all(|character| character == ' ' || character == '\t')
    }

    fn at_document_marker(&self, marker: &str) -> bool {
        self.column == 0
            && self.rest().starts_with(marker)
            && is_blank_or_line_break_or_end(self.peek_character(3))
    }

    fn at_any_document_marker(&self) -> bool {
        self.at_document_marker("---") || self.at_document_marker("...")
    }

    fn report(&mut self, kind: YamlSyntaxProblemKind, span: Span) {
        self.problems.push(YamlSyntaxProblem { span, kind });
    }

    fn push_token(&mut self, kind: TokenKind, span: Span) {
        self.tokens.push_back(Token { kind, span });
    }

    fn fetch_more_tokens(&mut self) {
        loop {
            let mut need_more_tokens = self.tokens.is_empty();
            if !need_more_tokens {
                self.mark_stale_simple_keys();
                let tokens_taken = self.tokens_taken;
                need_more_tokens = self
                    .simple_keys
                    .iter()
                    .any(|key| key.possible && key.token_number == tokens_taken);
            }
            if !need_more_tokens || self.stream_end_produced {
                return;
            }
            self.fetch_next_token();
        }
    }

    fn fetch_next_token(&mut self) {
        if !self.stream_start_produced {
            self.fetch_stream_start();
            return;
        }
        let token_starts_a_line = self.scan_to_next_token();
        self.mark_stale_simple_keys();
        if token_starts_a_line {
            self.report_flow_content_line_not_indented();
        }
        self.unroll_indent(Some(self.column));
        let in_flow = self.in_flow_context();
        let next = self.peek_character(1);
        match self.current() {
            None => self.fetch_stream_end(),
            Some('%') if self.column == 0 => self.fetch_directive(),
            Some('-') if self.at_document_marker("---") => {
                self.fetch_document_indicator(TokenKind::DocumentStart);
            }
            Some('.') if self.at_document_marker("...") => {
                self.fetch_document_indicator(TokenKind::DocumentEnd);
            }
            Some('[') => self.fetch_flow_collection_start(FlowCollectionKind::Sequence),
            Some('{') => self.fetch_flow_collection_start(FlowCollectionKind::Mapping),
            Some(']') => self.fetch_flow_collection_end(FlowCollectionKind::Sequence),
            Some('}') => self.fetch_flow_collection_end(FlowCollectionKind::Mapping),
            Some(',') if in_flow => self.fetch_flow_entry(),
            Some('-') if is_blank_or_line_break_or_end(next) => self.fetch_block_entry(),
            Some('?') if in_flow || is_blank_or_line_break_or_end(next) => self.fetch_key(),
            Some(':') if in_flow || is_blank_or_line_break_or_end(next) => self.fetch_value(),
            Some('*') => self.fetch_alias(),
            Some('&') => self.fetch_anchor(),
            Some('!') => self.fetch_tag(),
            Some('|' | '>') if !in_flow => self.fetch_block_scalar(),
            Some('\'' | '"') => self.fetch_quoted_scalar(),
            Some(character) if self.plain_scalar_can_start(character, next) => {
                if character == '-' && in_flow && is_flow_indicator(next) {
                    let start = self.position;
                    self.report(
                        YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator,
                        Span::between_offsets_saturating(start, start + 1),
                    );
                }
                self.fetch_plain_scalar(false);
            }
            Some(character) => {
                let start = self.position;
                let span = Span::between_offsets_saturating(start, start + character.len_utf8());
                self.report(
                    YamlSyntaxProblemKind::UnexpectedCharacter { character },
                    span,
                );
                self.fetch_plain_scalar(true);
            }
        }
    }

    fn plain_scalar_can_start(&self, character: char, next: Option<char>) -> bool {
        !is_indicator(character)
            || (character == '-' && !is_blank(next))
            || (!self.in_flow_context()
                && matches!(character, '?' | ':')
                && !is_blank_or_line_break_or_end(next))
    }

    fn scan_to_next_token(&mut self) -> bool {
        let mut starts_a_line = self.position == self.line_start;
        let mut tab_reported = false;
        loop {
            while let Some(character @ (' ' | '\t')) = self.current() {
                if character == '\t'
                    && !tab_reported
                    && !self.in_flow_context()
                    && self.simple_key_allowed
                {
                    // YamlDotNet 5.3.0 skips a tab only in flow context or where no simple key may
                    // start.
                    //
                    // - [`Scanner.cs`, lines 491 to 494][tab-as-whitespace]
                    //
                    // [tab-as-whitespace]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L491-L494
                    self.report(
                        YamlSyntaxProblemKind::TabInIndentation,
                        Span::between_offsets_saturating(self.position, self.position + 1),
                    );
                    tab_reported = true;
                }
                self.advance();
            }
            if self.current() == Some('#') {
                self.scan_comment();
            }
            if !is_line_break(self.current()) {
                break;
            }
            self.advance();
            starts_a_line = true;
            if !self.in_flow_context() {
                self.simple_key_allowed = true;
            }
        }
        starts_a_line
    }

    fn comment_can_start_here(&self) -> bool {
        self.position == self.line_start || self.slice(0, self.position).ends_with([' ', '\t'])
    }

    fn scan_comment(&mut self) {
        let start = self.position;
        if !self.comment_can_start_here() {
            self.report(
                YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
                Span::between_offsets_saturating(start, start + 1),
            );
        }
        let placement = if self.only_whitespace_since_line_start() {
            CommentPlacement::AloneOnLine
        } else {
            CommentPlacement::TrailingContent
        };
        while !is_line_break(self.current()) && self.current().is_some() {
            self.advance();
        }
        self.comments.push(Comment {
            span: Span::between_offsets_saturating(start, self.position),
            text_span: Span::between_offsets_saturating(start + 1, self.position),
            placement,
            one_based_line: one_based_line(self.line),
        });
    }

    fn mark_stale_simple_keys(&mut self) {
        let (line, utf16_position) = (self.line, self.utf16_position);
        let stale_keys: Vec<(usize, SimpleKey)> = self
            .simple_keys
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, key)| {
                key.possible
                    && (key.line != line
                        || utf16_position > key.utf16_position + MAXIMUM_IMPLICIT_KEY_LENGTH)
            })
            .collect();
        for (level, key) in stale_keys {
            self.discard_simple_key(level, key);
        }
    }

    fn discard_simple_key(&mut self, level: usize, key: SimpleKey) {
        if key.possible && key.required {
            // YamlDotNet 5.3.0 rejects a key at the block indentation without `U+003A`.
            //
            // - A stale simple key: [`Scanner.cs`, lines 245 to 249][stale-simple-key]
            // - A removed simple key: [`Scanner.cs`, lines 1992 to 1997][removed-simple-key]
            //
            // [stale-simple-key]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L245-L249
            // [removed-simple-key]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1992-L1997
            let index = key.token_number.saturating_sub(self.tokens_taken);
            let span = self
                .tokens
                .get(index)
                .map_or(empty_span_at(key.position), |token| token.span);
            self.report(YamlSyntaxProblemKind::MissingMappingValueIndicator, span);
        }
        if let Some(slot) = self.simple_keys.get_mut(level) {
            slot.possible = false;
        }
    }

    fn save_simple_key(&mut self) {
        if !self.simple_key_allowed {
            return;
        }
        let key = SimpleKey {
            possible: true,
            required: !self.in_flow_context() && self.indent == Some(self.column),
            token_number: self.tokens_taken + self.tokens.len(),
            position: self.position,
            utf16_position: self.utf16_position,
            line: self.line,
            column: self.column,
        };
        self.remove_simple_key();
        let level = self.open_flow_collections.len();
        if let Some(slot) = self.simple_keys.get_mut(level) {
            *slot = key;
        }
    }

    fn remove_simple_key(&mut self) {
        let level = self.open_flow_collections.len();
        if let Some(key) = self.simple_keys.get(level).copied() {
            self.discard_simple_key(level, key);
        }
    }

    fn roll_indent(
        &mut self,
        column: usize,
        token_number: Option<usize>,
        kind: TokenKind,
        position: usize,
    ) {
        if self.in_flow_context() || self.indent >= Some(column) {
            return;
        }
        self.indents.push(self.indent);
        self.indent = Some(column);
        let token = Token {
            kind,
            span: empty_span_at(position),
        };
        match token_number {
            Some(number) => {
                let index = number
                    .saturating_sub(self.tokens_taken)
                    .min(self.tokens.len());
                self.tokens.insert(index, token);
            }
            None => self.tokens.push_back(token),
        }
    }

    fn unroll_indent(&mut self, column: Option<usize>) {
        if self.in_flow_context() {
            return;
        }
        while self.indent > column {
            self.tokens.push_back(Token {
                kind: TokenKind::BlockEnd,
                span: empty_span_at(self.position),
            });
            self.indent = self.indents.pop().flatten();
        }
    }

    fn fetch_stream_start(&mut self) {
        self.stream_start_produced = true;
        self.simple_key_allowed = true;
        if self.rest().starts_with('\u{FEFF}') {
            let length = '\u{FEFF}'.len_utf8();
            self.byte_order_mark = Some(Span::between_offsets_saturating(0, length));
            self.position = length;
            self.line_start = length;
        }
        self.push_token(TokenKind::StreamStart, empty_span_at(self.position));
    }

    fn fetch_stream_end(&mut self) {
        self.close_all_flow_collections();
        self.unroll_indent(None);
        self.remove_simple_key();
        self.simple_key_allowed = false;
        self.stream_end_produced = true;
        self.push_token(TokenKind::StreamEnd, empty_span_at(self.position));
    }

    fn line_indentation(&self) -> usize {
        self.slice(self.line_start, self.position)
            .chars()
            .take_while(|character| *character == ' ')
            .count()
    }

    pub(super) fn continuation_line_is_not_indented(&self) -> bool {
        self.only_whitespace_since_line_start() && self.indent >= Some(self.line_indentation())
    }

    fn report_flow_content_line_not_indented(&mut self) {
        if self.in_flow_context()
            && self.current().is_some()
            && self.continuation_line_is_not_indented()
        {
            let start = self.position;
            let length = self.current().map_or(0, char::len_utf8);
            self.report(
                YamlSyntaxProblemKind::FlowContentLineNotIndented,
                Span::between_offsets_saturating(start, start + length),
            );
        }
    }

    fn close_all_flow_collections(&mut self) {
        while let Some(collection) = self.open_flow_collections.pop() {
            self.report(
                YamlSyntaxProblemKind::UnterminatedFlowCollection,
                collection.opening,
            );
            self.simple_keys
                .truncate(self.open_flow_collections.len() + 1);
            self.push_token(collection.kind.end_token(), empty_span_at(self.position));
        }
    }

    fn fetch_document_indicator(&mut self, kind: TokenKind) {
        self.close_all_flow_collections();
        self.unroll_indent(None);
        self.remove_simple_key();
        self.simple_key_allowed = false;
        let start = self.position;
        for _ in 0..3 {
            self.advance();
        }
        self.push_token(kind, Span::between_offsets_saturating(start, self.position));
    }

    fn fetch_flow_collection_start(&mut self, kind: FlowCollectionKind) {
        self.save_simple_key();
        let start = self.position;
        self.advance();
        let opening = Span::between_offsets_saturating(start, self.position);
        self.open_flow_collections
            .push(OpenFlowCollection { kind, opening });
        if self.open_flow_collections.len() <= self.maximum_tracked_flow_depth {
            self.simple_keys.push(SimpleKey::default());
        }
        self.simple_key_allowed = true;
        let token = match kind {
            FlowCollectionKind::Sequence => TokenKind::FlowSequenceStart,
            FlowCollectionKind::Mapping => TokenKind::FlowMappingStart,
        };
        self.push_token(token, opening);
    }

    fn fetch_flow_collection_end(&mut self, found: FlowCollectionKind) {
        let start = self.position;
        self.advance();
        let span = Span::between_offsets_saturating(start, self.position);
        let Some(collection) = self.open_flow_collections.last().copied() else {
            let character = found.closing_character();
            self.report(
                YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character },
                span,
            );
            return;
        };
        if collection.kind != found {
            self.report(
                YamlSyntaxProblemKind::MismatchedFlowCollectionEnd {
                    expected: collection.kind.closing_character(),
                    found: found.closing_character(),
                },
                span,
            );
        }
        self.remove_simple_key();
        self.open_flow_collections.pop();
        self.simple_keys
            .truncate(self.open_flow_collections.len() + 1);
        self.simple_key_allowed = false;
        self.push_token(collection.kind.end_token(), span);
    }

    fn fetch_flow_entry(&mut self) {
        self.remove_simple_key();
        self.simple_key_allowed = true;
        let start = self.position;
        self.advance();
        self.push_token(
            TokenKind::FlowEntry,
            Span::between_offsets_saturating(start, self.position),
        );
    }

    fn fetch_block_entry(&mut self) {
        let start = self.position;
        if self.in_flow_context() || !self.simple_key_allowed {
            self.advance();
            self.report(
                YamlSyntaxProblemKind::SequenceEntryNotAllowed,
                Span::between_offsets_saturating(start, self.position),
            );
            return;
        }
        self.roll_indent(self.column, None, TokenKind::BlockSequenceStart, start);
        self.remove_simple_key();
        self.simple_key_allowed = true;
        self.advance();
        self.push_token(
            TokenKind::BlockEntry,
            Span::between_offsets_saturating(start, self.position),
        );
    }

    fn fetch_key(&mut self) {
        let start = self.position;
        if !self.in_flow_context() {
            if !self.simple_key_allowed {
                self.advance();
                self.report(
                    YamlSyntaxProblemKind::MappingKeyNotAllowed,
                    Span::between_offsets_saturating(start, self.position),
                );
                return;
            }
            self.roll_indent(self.column, None, TokenKind::BlockMappingStart, start);
        }
        self.remove_simple_key();
        self.simple_key_allowed = !self.in_flow_context();
        self.advance();
        self.push_token(
            TokenKind::Key { explicit: true },
            Span::between_offsets_saturating(start, self.position),
        );
    }

    fn fetch_value(&mut self) {
        let start = self.position;
        let key = self
            .simple_keys
            .get(self.open_flow_collections.len())
            .copied()
            .unwrap_or_default();
        if key.possible {
            let index = key
                .token_number
                .saturating_sub(self.tokens_taken)
                .min(self.tokens.len());
            self.tokens.insert(
                index,
                Token {
                    kind: TokenKind::Key { explicit: false },
                    span: empty_span_at(key.position),
                },
            );
            self.roll_indent(
                key.column,
                Some(key.token_number),
                TokenKind::BlockMappingStart,
                key.position,
            );
            if let Some(slot) = self.simple_keys.get_mut(self.open_flow_collections.len()) {
                slot.possible = false;
            }
            self.simple_key_allowed = false;
        } else {
            if !self.in_flow_context() {
                if self.simple_key_allowed {
                    self.roll_indent(self.column, None, TokenKind::BlockMappingStart, start);
                } else {
                    self.report(
                        YamlSyntaxProblemKind::MappingValueNotAllowed,
                        Span::between_offsets_saturating(start, start + 1),
                    );
                }
            }
            self.simple_key_allowed = !self.in_flow_context() && self.simple_key_allowed;
        }
        self.advance();
        self.push_token(
            TokenKind::Value,
            Span::between_offsets_saturating(start, self.position),
        );
    }
}
