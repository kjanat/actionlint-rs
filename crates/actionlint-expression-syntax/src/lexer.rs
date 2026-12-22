use actionlint_github_runner_compatibility::parse_runner_number;
use actionlint_source_text::{ByteOffset, Span};

use crate::syntax_errors::{SyntaxError, SyntaxErrorKind, UnexpectedInput};
use crate::tokens::{Token, TokenKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExpressionTermination {
    EndOfText,
    ClosingBraces,
}

pub(crate) fn byte_offset(index: usize) -> ByteOffset {
    ByteOffset::from_usize(index).unwrap_or(ByteOffset::new(u32::MAX))
}

pub(crate) fn byte_span(start: usize, end: usize) -> Span {
    Span::empty_at(byte_offset(start)).cover(Span::empty_at(byte_offset(end)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexedExpression {
    pub tokens: Vec<Token>,
    pub error: Option<SyntaxError>,
}

pub fn lex_expression(text: &str) -> LexedExpression {
    lex_until_end_of_expression(text, ExpressionTermination::EndOfText)
}

pub(crate) fn lex_until_end_of_expression(
    text: &str,
    termination: ExpressionTermination,
) -> LexedExpression {
    let mut lexer = Lexer::new(text, termination);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next_token();
        if let Some(error) = lexer.take_first_error() {
            return LexedExpression {
                tokens,
                error: Some(error),
            };
        }
        tokens.push(token);
        if token.kind == TokenKind::EndOfExpression {
            return LexedExpression {
                tokens,
                error: None,
            };
        }
    }
}

pub(crate) struct Lexer<'text> {
    text: &'text str,
    position: usize,
    token_start: usize,
    termination: ExpressionTermination,
    first_error: Option<SyntaxError>,
    previous_token: Option<TokenKind>,
}

impl<'text> Lexer<'text> {
    pub(crate) fn new(text: &'text str, termination: ExpressionTermination) -> Self {
        let position = if text.starts_with('\u{feff}') {
            '\u{feff}'.len_utf8()
        } else {
            0
        };
        Self {
            text,
            position,
            token_start: position,
            termination,
            first_error: None,
            previous_token: None,
        }
    }

    pub(crate) fn take_first_error(&mut self) -> Option<SyntaxError> {
        self.first_error.take()
    }

    pub(crate) fn next_token(&mut self) -> Token {
        let token = self.read_token();
        self.previous_token = Some(token.kind);
        token
    }

    fn read_token(&mut self) -> Token {
        // The runner skips every character for which `Char.IsWhiteSpace` holds.
        //
        // - [`LexicalAnalyzer.cs`, line 23][whitespace]
        //
        // [whitespace]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/LexicalAnalyzer.cs#L23
        while let Some(whitespace) = self
            .peek_character()
            .filter(|character| character.is_whitespace())
        {
            self.advance(whitespace.len_utf8());
        }
        self.token_start = self.position;
        let Some(byte) = self.peek() else {
            return match self.termination {
                ExpressionTermination::EndOfText => self.finish(TokenKind::EndOfExpression),
                ExpressionTermination::ClosingBraces => {
                    self.record_error(
                        SyntaxErrorKind::UnexpectedEndOfInput,
                        byte_span(self.position, self.position),
                    );
                    self.failed_token()
                }
            };
        };
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => self.lex_identifier(),
            b'0'..=b'9' | b'-' | b'+' => self.lex_number(),
            b'.' if self.number_may_start() => self.lex_number(),
            b'\'' => self.lex_string(),
            b'}' => self.lex_closing_braces(),
            b'!' => self.lex_optional_equals_suffix(TokenKind::Not, TokenKind::NotEqual),
            b'<' => self.lex_optional_equals_suffix(TokenKind::Less, TokenKind::LessOrEqual),
            b'>' => self.lex_optional_equals_suffix(TokenKind::Greater, TokenKind::GreaterOrEqual),
            b'=' => self.lex_doubled_character(b'=', TokenKind::Equal, |found| {
                SyntaxErrorKind::UnexpectedInputInEqualityOperator { found }
            }),
            b'&' => self.lex_doubled_character(b'&', TokenKind::And, |found| {
                SyntaxErrorKind::UnexpectedInputInAndOperator { found }
            }),
            b'|' => self.lex_doubled_character(b'|', TokenKind::Or, |found| {
                SyntaxErrorKind::UnexpectedInputInOrOperator { found }
            }),
            b'(' => self.lex_single_character(TokenKind::LeftParenthesis),
            b')' => self.lex_single_character(TokenKind::RightParenthesis),
            b'[' => self.lex_single_character(TokenKind::LeftBracket),
            b']' => self.lex_single_character(TokenKind::RightBracket),
            b'.' => self.lex_single_character(TokenKind::Dot),
            b'*' => self.lex_single_character(TokenKind::Star),
            b',' => self.lex_single_character(TokenKind::Comma),
            0 => {
                self.record_error(
                    SyntaxErrorKind::NulCharacter,
                    byte_span(self.position, self.position + 1),
                );
                self.failed_token()
            }
            _ => self.unexpected_character(|found| {
                SyntaxErrorKind::UnexpectedCharacterInExpression { found }
            }),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.position).copied()
    }

    fn peek_character(&self) -> Option<char> {
        self.text
            .get(self.position..)
            .and_then(|rest| rest.chars().next())
    }

    fn advance(&mut self, byte_count: usize) {
        self.position += byte_count;
    }

    fn eat(&mut self) -> Option<u8> {
        let width = self.peek_character().map_or(0, char::len_utf8);
        self.advance(width);
        self.peek()
    }

    /// The runner ends a keyword, a number and an unexpected token at these characters.
    ///
    /// - [`LexicalAnalyzer.cs`, lines 296 to 316][token-boundary]
    ///
    /// [token-boundary]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/LexicalAnalyzer.cs#L296-L316
    fn is_token_boundary(&self, character: char) -> bool {
        character.is_whitespace()
            || matches!(
                character,
                '(' | '[' | ')' | ']' | ',' | '.' | '!' | '>' | '<' | '=' | '&' | '|'
            )
            || (character == '}' && self.termination == ExpressionTermination::ClosingBraces)
    }

    fn end_of_unexpected_token(&self) -> usize {
        let rest = self.text.get(self.position..).unwrap_or_default();
        let length = rest
            .char_indices()
            .find(|(_, character)| self.is_token_boundary(*character))
            .map_or(rest.len(), |(index, _)| index);
        self.position + length
    }

    fn record_error(&mut self, kind: SyntaxErrorKind, span: Span) {
        if self.first_error.is_none() {
            self.first_error = Some(SyntaxError { kind, span });
        }
    }

    fn finish(&self, kind: TokenKind) -> Token {
        Token {
            kind,
            span: byte_span(self.token_start, self.position),
        }
    }

    fn failed_token(&self) -> Token {
        Token {
            kind: TokenKind::EndOfExpression,
            span: byte_span(self.token_start, self.token_start),
        }
    }

    /// The runner reads an operator character without its second character, and a `}`, together
    /// with the text up to the next token boundary as one unexpected token, and it reports the
    /// start of that token.
    ///
    /// - the operator: [`LexicalAnalyzer.cs`, lines 285 to 293][unexpected-operator]
    /// - the position: [`ParseException.cs`, line 57][parse-exception-position]
    ///
    /// [unexpected-operator]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/LexicalAnalyzer.cs#L285-L293
    /// [parse-exception-position]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/ParseException.cs#L57
    fn unexpected_input(&mut self, error: fn(UnexpectedInput) -> SyntaxErrorKind) -> Token {
        let found = self
            .peek_character()
            .map_or(UnexpectedInput::EndOfInput, UnexpectedInput::Character);
        self.record_error(
            error(found),
            byte_span(self.token_start, self.end_of_unexpected_token()),
        );
        self.failed_token()
    }

    fn unexpected_character(&mut self, error: impl FnOnce(char) -> SyntaxErrorKind) -> Token {
        let found = self.peek_character().unwrap_or(char::REPLACEMENT_CHARACTER);
        self.record_error(
            error(found),
            byte_span(self.position, self.position + found.len_utf8()),
        );
        self.failed_token()
    }

    /// The runner reads a keyword up to the next token boundary, and a keyword with another
    /// character than a letter, a digit, `_` or `-` is one unexpected token.
    ///
    /// - [`LexicalAnalyzer.cs`, lines 142 to 155 and 206 to 210][keyword-token]
    ///
    /// [keyword-token]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/LexicalAnalyzer.cs#L142-L210
    fn lex_identifier(&mut self) -> Token {
        while matches!(
            self.eat(),
            Some(b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-')
        ) {}
        let illegal_character = self
            .peek_character()
            .filter(|character| *character != '}' && !self.is_token_boundary(*character));
        let Some(found) = illegal_character else {
            return self.finish(TokenKind::Identifier);
        };
        let kind = if found == '\0' {
            SyntaxErrorKind::NulCharacter
        } else {
            SyntaxErrorKind::IllegalCharacterInName { found }
        };
        self.record_error(
            kind,
            byte_span(self.token_start, self.end_of_unexpected_token()),
        );
        self.failed_token()
    }

    /// A number may start with `.` after these tokens.
    ///
    /// - [`LexicalAnalyzer.cs`, lines 87 to 98][leading-dot-number]
    ///
    /// [leading-dot-number]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/LexicalAnalyzer.cs#L87-L98
    fn number_may_start(&self) -> bool {
        match self.previous_token {
            None => true,
            Some(kind) => matches!(
                kind,
                TokenKind::Comma
                    | TokenKind::LeftParenthesis
                    | TokenKind::LeftBracket
                    | TokenKind::Not
                    | TokenKind::Less
                    | TokenKind::LessOrEqual
                    | TokenKind::Greater
                    | TokenKind::GreaterOrEqual
                    | TokenKind::Equal
                    | TokenKind::NotEqual
                    | TokenKind::And
                    | TokenKind::Or
            ),
        }
    }

    /// The number token ends at a token boundary other than `.`. GitHub reads an infinity only in
    /// the spelling `Infinity`, and rejected `-infinity` at load in run 50148306002.
    ///
    /// - [`LexicalAnalyzer.cs`, lines 121 to 128][number-token]
    ///
    /// [number-token]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/LexicalAnalyzer.cs#L121-L128
    fn lex_number(&mut self) -> Token {
        self.eat();
        while let Some(character) = self.peek_character() {
            if character != '.' && self.is_token_boundary(character) {
                break;
            }
            self.advance(character.len_utf8());
        }
        let text = self
            .text
            .get(self.token_start..self.position)
            .unwrap_or_default();
        let value = parse_runner_number(text);
        let infinity_in_another_case = value.is_infinite()
            && !text.bytes().any(|byte| byte.is_ascii_digit())
            && !matches!(text, "Infinity" | "-Infinity" | "+Infinity");
        if value.is_nan() || infinity_in_another_case {
            self.record_error(
                SyntaxErrorKind::UnrecognizedNumber,
                byte_span(self.token_start, self.position),
            );
            return self.failed_token();
        }
        if value.is_infinite() && text.bytes().any(|byte| byte.is_ascii_digit()) {
            self.record_error(
                SyntaxErrorKind::NumberOutsideTheDoubleRange,
                byte_span(self.token_start, self.position),
            );
            return self.failed_token();
        }
        let digits = text.strip_prefix('-').unwrap_or(text);
        if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
            self.finish(TokenKind::IntegerLiteral)
        } else {
            self.finish(TokenKind::FloatLiteral)
        }
    }

    /// The runner reads every character up to the closing quote into a string, U+0000 included.
    ///
    /// - [`LexicalAnalyzer.cs`, lines 213 to 247][string-token]
    ///
    /// [string-token]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/LexicalAnalyzer.cs#L213-L247
    fn lex_string(&mut self) -> Token {
        loop {
            match self.eat() {
                Some(b'\'') => {
                    if self.eat() != Some(b'\'') {
                        return self.finish(TokenKind::StringLiteral);
                    }
                }
                None => {
                    self.record_error(
                        SyntaxErrorKind::UnterminatedStringLiteral,
                        byte_span(self.position, self.position),
                    );
                    return self.failed_token();
                }
                Some(_) => {}
            }
        }
    }

    fn lex_closing_braces(&mut self) -> Token {
        if self.eat() != Some(b'}') {
            return self.unexpected_input(|found| {
                SyntaxErrorKind::UnexpectedInputInClosingBraces { found }
            });
        }
        self.advance(1);
        if self.peek() == Some(0) {
            self.record_error(
                SyntaxErrorKind::NulCharacter,
                byte_span(self.position, self.position + 1),
            );
        }
        if self.termination == ExpressionTermination::EndOfText {
            self.record_error(
                SyntaxErrorKind::ClosingBracesBeforeEndOfText,
                byte_span(self.token_start, self.text.len()),
            );
        }
        self.finish(TokenKind::EndOfExpression)
    }

    fn lex_optional_equals_suffix(
        &mut self,
        without_equals: TokenKind,
        with_equals: TokenKind,
    ) -> Token {
        if self.eat() == Some(b'=') {
            self.advance(1);
            return self.finish(with_equals);
        }
        self.finish(without_equals)
    }

    fn lex_doubled_character(
        &mut self,
        character: u8,
        kind: TokenKind,
        error: fn(UnexpectedInput) -> SyntaxErrorKind,
    ) -> Token {
        if self.eat() != Some(character) {
            return self.unexpected_input(error);
        }
        self.advance(1);
        self.finish(kind)
    }

    fn lex_single_character(&mut self, kind: TokenKind) -> Token {
        self.advance(1);
        self.finish(kind)
    }
}
