use actionlint_diagnostics::source_text::Span;

use crate::scalar_source_map::DecodedScalarBuilder;
use crate::scalar_source_map::ScalarSourceSegmentOrigin;
use crate::scanner::Scanner;
use crate::scanner::is_blank;
use crate::scanner::is_line_break;
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::BlockScalarChompingIndicator;
use crate::syntax_tree::BlockScalarHeader;
use crate::syntax_tree::ScalarStyle;
use crate::tokens::ScalarToken;
use crate::tokens::TokenKind;

#[derive(Debug, Clone, Copy)]
struct EmptyLines {
    count: usize,
    end_of_last_line_break: usize,
}

#[derive(Debug, Clone, Copy)]
struct ContentLine {
    line_break_start: usize,
    line_break_end: Option<usize>,
    starts_with_blank: bool,
}

impl Scanner<'_> {
    pub(super) fn fetch_block_scalar(&mut self) {
        self.remove_simple_key();
        self.simple_key_allowed = true;
        let start = self.position;
        let literal = self.current() == Some('|');
        self.advance();
        let header = self.scan_block_scalar_indicators();
        let header_end = self.position;
        self.finish_block_scalar_header_line();
        let parent = self.indent;
        let mut content_indent = header.explicit_indentation_indicator.map(|indicator| {
            let indicator = usize::from(indicator);
            parent.map_or(indicator, |parent| parent + indicator)
        });
        let first_line_start = self.position;
        let mut builder = DecodedScalarBuilder::new(first_line_start);
        let mut content_end = header_end;
        let mut previous: Option<ContentLine> = None;
        let mut empty_lines = self.consume_block_scalar_empty_lines(&mut content_indent, parent);
        while let Some(indent) = content_indent {
            if self.column != indent || self.current().is_none() || self.at_any_document_marker() {
                break;
            }
            let starts_with_blank = is_blank(self.current());
            match previous {
                None => builder.push_replaced(
                    &"\n".repeat(empty_lines.count),
                    first_line_start..self.position,
                    ScalarSourceSegmentOrigin::LineBreaks,
                ),
                Some(line) => {
                    let folds = !literal && !line.starts_with_blank && !starts_with_blank;
                    let decoded = match (folds, empty_lines.count) {
                        (true, 0) => " ".to_owned(),
                        (true, count) => "\n".repeat(count),
                        (false, count) => "\n".repeat(count + 1),
                    };
                    builder.push_replaced(
                        &decoded,
                        line.line_break_start..self.position,
                        ScalarSourceSegmentOrigin::LineBreaks,
                    );
                }
            }
            let line_start = self.position;
            while !is_line_break(self.current()) && self.current().is_some() {
                self.advance();
            }
            builder.push_copied(self.slice(line_start, self.position), line_start);
            content_end = self.position;
            let line_break_start = self.position;
            self.advance();
            let line_break_end = (self.position > line_break_start).then_some(self.position);
            previous = Some(ContentLine {
                line_break_start,
                line_break_end,
                starts_with_blank,
            });
            empty_lines = self.consume_block_scalar_empty_lines(&mut content_indent, parent);
        }
        self.append_chomped_line_breaks(
            header.chomping,
            previous,
            empty_lines,
            first_line_start,
            &mut builder,
        );
        let (value, source_map) = builder.finish();
        let style = if literal {
            ScalarStyle::Literal(header)
        } else {
            ScalarStyle::Folded(header)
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

    fn append_chomped_line_breaks(
        &self,
        chomping: BlockScalarChompingIndicator,
        previous: Option<ContentLine>,
        empty_lines: EmptyLines,
        first_line_start: usize,
        builder: &mut DecodedScalarBuilder,
    ) {
        let final_line_break =
            previous.and_then(|line| line.line_break_end.map(|end| (line.line_break_start, end)));
        match (chomping, previous, final_line_break) {
            (BlockScalarChompingIndicator::Strip, _, _) | (_, Some(_), None) => {}
            (BlockScalarChompingIndicator::Clip, None, _) => {}
            (BlockScalarChompingIndicator::Clip, Some(_), Some((start, end))) => {
                builder.push_replaced("\n", start..end, ScalarSourceSegmentOrigin::LineBreaks);
            }
            (BlockScalarChompingIndicator::Keep, None, _) => builder.push_replaced(
                &"\n".repeat(empty_lines.count),
                first_line_start..empty_lines.end_of_last_line_break,
                ScalarSourceSegmentOrigin::LineBreaks,
            ),
            (BlockScalarChompingIndicator::Keep, Some(_), Some((start, _))) => builder
                .push_replaced(
                    &"\n".repeat(empty_lines.count + 1),
                    start..empty_lines.end_of_last_line_break,
                    ScalarSourceSegmentOrigin::LineBreaks,
                ),
        }
    }

    fn scan_block_scalar_indicators(&mut self) -> BlockScalarHeader {
        let mut chomping = None;
        let mut explicit_indentation_indicator = None;
        loop {
            match self.current() {
                Some('+') if chomping.is_none() => {
                    chomping = Some(BlockScalarChompingIndicator::Keep)
                }
                Some('-') if chomping.is_none() => {
                    chomping = Some(BlockScalarChompingIndicator::Strip)
                }
                Some(digit @ '1'..='9') if explicit_indentation_indicator.is_none() => {
                    explicit_indentation_indicator = digit
                        .to_digit(10)
                        .and_then(|value| u8::try_from(value).ok());
                }
                Some('0') if explicit_indentation_indicator.is_none() => {
                    self.report(
                        YamlSyntaxProblemKind::InvalidBlockScalarHeader,
                        Span::between_offsets_saturating(self.position, self.position + 1),
                    );
                }
                _ => break,
            }
            self.advance();
        }
        BlockScalarHeader {
            chomping: chomping.unwrap_or(BlockScalarChompingIndicator::Clip),
            explicit_indentation_indicator,
        }
    }

    fn finish_block_scalar_header_line(&mut self) {
        while is_blank(self.current()) {
            self.advance();
        }
        if self.current() == Some('#') {
            self.scan_comment();
        }
        if !is_line_break(self.current()) && self.current().is_some() {
            let start = self.position;
            while !is_line_break(self.current()) && self.current().is_some() {
                self.advance();
            }
            self.report(
                YamlSyntaxProblemKind::InvalidBlockScalarHeader,
                Span::between_offsets_saturating(start, self.position),
            );
        }
        self.advance();
    }

    fn consume_block_scalar_empty_lines(
        &mut self,
        content_indent: &mut Option<usize>,
        parent: Option<usize>,
    ) -> EmptyLines {
        let mut empty_lines = EmptyLines {
            count: 0,
            end_of_last_line_break: self.position,
        };
        let mut deepest_column = 0;
        loop {
            while self.current() == Some(' ')
                && content_indent.is_none_or(|indent| self.column < indent)
            {
                self.advance();
            }
            deepest_column = deepest_column.max(self.column);
            if self.current() == Some('\t')
                && content_indent.is_none_or(|indent| self.column < indent)
            {
                // YamlDotNet 5.3.0 rejects a tab where block scalar indentation is expected.
                //
                // - [`Scanner.cs`, lines 1527 to 1530][block-scalar-tab]
                //
                // [block-scalar-tab]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1527-L1530
                self.report(
                    YamlSyntaxProblemKind::TabInIndentation,
                    Span::between_offsets_saturating(self.position, self.position + 1),
                );
                let line_is_empty = self
                    .rest()
                    .chars()
                    .take_while(|character| !matches!(character, '\n' | '\r'))
                    .all(|character| character == ' ' || character == '\t');
                if !line_is_empty {
                    break;
                }
                while is_blank(self.current()) {
                    self.advance();
                }
            }
            if !is_line_break(self.current()) {
                break;
            }
            self.advance();
            empty_lines.count += 1;
            empty_lines.end_of_last_line_break = self.position;
        }
        if content_indent.is_none() && self.current().is_some() {
            // YamlDotNet 5.3.0 indents block scalar content by at least one column.
            //
            // - [`Scanner.cs`, line 1550][block-scalar-indentation]
            //
            // [block-scalar-indentation]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1550
            *content_indent = Some(deepest_column.max(parent.map_or(1, |parent| parent + 1)));
        }
        empty_lines
    }
}
