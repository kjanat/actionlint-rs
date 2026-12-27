use actionlint_diagnostics::source_text::Span;

use crate::scanner::Scanner;
use crate::scanner::is_blank;
use crate::scanner::is_blank_or_line_break_or_end;
use crate::scanner::is_flow_indicator;
use crate::scanner::is_line_break;
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::DirectiveKind;
use crate::syntax_tree::TagNotation;
use crate::tokens::TokenKind;

const MAXIMUM_VERSION_NUMBER_LENGTH: usize = 9;

fn is_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '-' || character == '_'
}

fn is_tag_uri_character(character: char) -> bool {
    is_word_character(character) || ";/?:@&=+$,.!~*'()[]%".contains(character)
}

fn ends_anchor_name(character: Option<char>) -> bool {
    is_blank_or_line_break_or_end(character)
        || character.is_some_and(|character| "?:,]}%@`".contains(character))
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
        while self.current().is_some_and(is_word_character) {
            self.advance();
        }
        let mut unsupported_character_reported = false;
        if let Some(character) = self.current()
            && !ends_anchor_name(Some(character))
        {
            // YamlDotNet 5.3.0 reads anchor and alias names from ASCII letters, digits, `U+002D`
            // and `U+005F`.
            //
            // - [`Scanner.cs`, lines 1158 to 1173][anchor-name]
            //
            // [anchor-name]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1158-L1173
            //
            // YamlDotNet reports `&a.` from the `&` through the character: case
            // `yamldotnet-probe/anchor-with-full-stop` of `yamldotnet_verdicts.json` reads
            // "(Line: 1, Col: 1) - (Line: 1, Col: 3)".
            let length = character.len_utf8();
            self.report(
                YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character },
                Span::between_offsets_saturating(start, self.position + length),
            );
            unsupported_character_reported = true;
            while !is_blank_or_line_break_or_end(self.current())
                && !is_flow_indicator(self.current())
            {
                self.advance();
            }
        }
        let name = self.slice(name_start, self.position).to_owned();
        let span = Span::between_offsets_saturating(start, self.position);
        match (name.is_empty(), alias) {
            (true, _) if unsupported_character_reported => {}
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
        let notation = if self.peek_character(1) == Some('<') {
            self.scan_verbatim_tag(start)
        } else {
            self.scan_shorthand_tag(start)
        };
        if !is_blank_or_line_break_or_end(self.current()) {
            // YamlDotNet 5.3.0 requires whitespace or a line break after a tag.
            //
            // - [`Scanner.cs`, lines 1286 to 1289][tag-end]
            //
            // [tag-end]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1286-L1289
            let invalid_start = self.position;
            while !is_blank_or_line_break_or_end(self.current())
                && !is_flow_indicator(self.current())
            {
                self.advance();
            }
            let invalid_end = if self.position > invalid_start {
                self.position
            } else {
                invalid_start + self.current().map_or(0, char::len_utf8)
            };
            self.report(
                YamlSyntaxProblemKind::InvalidTag,
                Span::between_offsets_saturating(invalid_start, invalid_end),
            );
        }
        self.push_token(
            TokenKind::Tag(notation),
            Span::between_offsets_saturating(start, self.position),
        );
    }

    fn scan_verbatim_tag(&mut self, start: usize) -> TagNotation {
        self.advance();
        self.advance();
        let uri_start = self.position;
        self.scan_tag_uri(false);
        let uri = self.slice(uri_start, self.position).to_owned();
        if self.current() == Some('>') {
            self.advance();
            if uri.is_empty() {
                self.report(
                    YamlSyntaxProblemKind::InvalidTag,
                    Span::between_offsets_saturating(start, self.position),
                );
            }
        } else {
            self.report(
                YamlSyntaxProblemKind::UnterminatedVerbatimTag,
                Span::between_offsets_saturating(start, self.position),
            );
        }
        TagNotation::Verbatim { uri }
    }

    fn scan_shorthand_tag(&mut self, start: usize) -> TagNotation {
        self.advance();
        while self.current().is_some_and(is_word_character) {
            self.advance();
        }
        if self.current() == Some('!') {
            self.advance();
            let handle = self.slice(start, self.position).to_owned();
            let suffix_start = self.position;
            self.scan_tag_uri(true);
            let suffix = self.slice(suffix_start, self.position).to_owned();
            if suffix.is_empty() {
                self.report(
                    YamlSyntaxProblemKind::InvalidTag,
                    Span::between_offsets_saturating(start, self.position),
                );
            }
            return TagNotation::Shorthand { handle, suffix };
        }
        self.scan_tag_uri(true);
        let suffix_start = start + '!'.len_utf8();
        let suffix = self.slice(suffix_start, self.position).to_owned();
        if suffix.is_empty() {
            // YamlDotNet 5.3.0 requires a tag suffix after `U+0021`.
            //
            // - [`Scanner.cs`, lines 2162 to 2165][tag-suffix]
            //
            // [tag-suffix]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L2162-L2165
            self.report(
                YamlSyntaxProblemKind::NonSpecificTag,
                Span::between_offsets_saturating(start, self.position),
            );
            return TagNotation::NonSpecific;
        }
        TagNotation::Shorthand {
            handle: "!".to_owned(),
            suffix,
        }
    }

    fn scan_tag_uri(&mut self, report_characters_outside_the_specification: bool) {
        let mut character_outside_the_specification_reported = false;
        while let Some(character) = self
            .current()
            .filter(|character| is_tag_uri_character(*character))
        {
            if character == '%' {
                let escape_start = self.position;
                if !self.scan_uri_escape() {
                    // YamlDotNet 5.3.0 requires `U+0025` to start a UTF-8 sequence of escaped
                    // octets.
                    //
                    // - [`Scanner.cs`, lines 2174 to 2238][uri-escapes]
                    //
                    // [uri-escapes]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L2174-L2238
                    if self.position == escape_start {
                        self.advance();
                    }
                    self.report(
                        YamlSyntaxProblemKind::InvalidTag,
                        Span::between_offsets_saturating(escape_start, self.position),
                    );
                }
                continue;
            }
            if report_characters_outside_the_specification
                && !character_outside_the_specification_reported
                && matches!(character, '!' | ',' | '[' | ']')
            {
                self.report(
                    YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification {
                        character,
                    },
                    Span::between_offsets_saturating(self.position, self.position + 1),
                );
                character_outside_the_specification_reported = true;
            }
            self.advance();
        }
    }

    fn scan_uri_escape(&mut self) -> bool {
        let mut remaining_octets = 0_usize;
        loop {
            let octet = match (
                self.current(),
                self.peek_character(1),
                self.peek_character(2),
            ) {
                (Some('%'), Some(high), Some(low)) => high
                    .to_digit(16)
                    .zip(low.to_digit(16))
                    .map(|(high, low)| high * 16 + low),
                _ => None,
            };
            let Some(octet) = octet else {
                return false;
            };
            if remaining_octets == 0 {
                remaining_octets = match octet {
                    octet if octet & 0x80 == 0x00 => 1,
                    octet if octet & 0xE0 == 0xC0 => 2,
                    octet if octet & 0xF0 == 0xE0 => 3,
                    octet if octet & 0xF8 == 0xF0 => 4,
                    _ => return false,
                };
            } else if octet & 0xC0 != 0x80 {
                return false;
            }
            for _ in 0..3 {
                self.advance();
            }
            remaining_octets -= 1;
            if remaining_octets == 0 {
                return true;
            }
        }
    }

    pub(super) fn fetch_directive(&mut self) {
        self.close_all_flow_collections();
        self.unroll_indent(None);
        self.remove_simple_key();
        self.simple_key_allowed = false;
        let start = self.position;
        self.advance();
        let name_start = self.position;
        while self.current().is_some_and(is_word_character) {
            self.advance();
        }
        let name = self.slice(name_start, self.position).to_owned();
        let kind = if name.is_empty() || !is_blank_or_line_break_or_end(self.current()) {
            None
        } else {
            match name.as_str() {
                "YAML" => self.scan_yaml_version_parameters(),
                "TAG" => self.scan_tag_directive_parameters(),
                _ => {
                    // YamlDotNet 5.3.0 reads only the `YAML` and `TAG` directives.
                    //
                    // - [`Scanner.cs`, lines 732 to 744][directive-names]
                    //
                    // [directive-names]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L732-L744
                    self.report(
                        YamlSyntaxProblemKind::UnknownDirective { name: name.clone() },
                        Span::between_offsets_saturating(start, self.position),
                    );
                    while !is_line_break(self.current())
                        && self.current().is_some()
                        && !self.at_directive_comment()
                    {
                        self.advance();
                    }
                    Some(DirectiveKind::Reserved { name })
                }
            }
        };
        let end = self.position;
        while is_blank(self.current()) {
            self.advance();
        }
        if kind.is_some() && self.current() == Some('#') {
            self.scan_comment();
        }
        let line_is_finished = is_line_break(self.current()) || self.current().is_none();
        match kind {
            Some(kind) if line_is_finished => self.push_token(
                TokenKind::Directive(kind),
                Span::between_offsets_saturating(start, end),
            ),
            _ => {
                while !is_line_break(self.current()) && self.current().is_some() {
                    self.advance();
                }
                self.report(
                    YamlSyntaxProblemKind::InvalidDirective,
                    Span::between_offsets_saturating(start, self.position),
                );
            }
        }
    }

    fn at_directive_comment(&self) -> bool {
        self.current() == Some('#') && self.comment_can_start_here()
    }

    fn skip_blanks(&mut self) {
        while is_blank(self.current()) {
            self.advance();
        }
    }

    fn scan_version_number(&mut self) -> Option<u32> {
        let digits_start = self.position;
        while self
            .current()
            .is_some_and(|character| character.is_ascii_digit())
        {
            self.advance();
        }
        let digits = self.slice(digits_start, self.position);
        if digits.is_empty() || digits.len() > MAXIMUM_VERSION_NUMBER_LENGTH {
            return None;
        }
        digits.parse().ok()
    }

    fn scan_yaml_version_parameters(&mut self) -> Option<DirectiveKind> {
        self.skip_blanks();
        let major = self.scan_version_number()?;
        if self.current() != Some('.') {
            return None;
        }
        self.advance();
        let minor = self.scan_version_number()?;
        Some(DirectiveKind::YamlVersion { major, minor })
    }

    fn scan_tag_directive_parameters(&mut self) -> Option<DirectiveKind> {
        self.skip_blanks();
        let handle_start = self.position;
        if self.current() != Some('!') {
            return None;
        }
        self.advance();
        while self.current().is_some_and(is_word_character) {
            self.advance();
        }
        if self.current() == Some('!') {
            self.advance();
        }
        let handle = self.slice(handle_start, self.position).to_owned();
        if !(handle == "!" || handle.ends_with('!')) || !is_blank(self.current()) {
            return None;
        }
        self.skip_blanks();
        let prefix_start = self.position;
        self.scan_tag_uri(false);
        let prefix = self.slice(prefix_start, self.position).to_owned();
        if prefix.is_empty() || !is_blank_or_line_break_or_end(self.current()) {
            return None;
        }
        Some(DirectiveKind::TagHandle { handle, prefix })
    }
}
