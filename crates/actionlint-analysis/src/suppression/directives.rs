use std::cell::OnceCell;
use std::collections::HashMap;

use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::LineColumn;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::ProjectDocument;
use actionlint_yaml_syntax::Comment;
use actionlint_yaml_syntax::CommentPlacement;

use crate::legacy_rule_names::LegacyRuleNames;
use crate::rule_declarations::RuleDeclaration;
use crate::rule_selectors::SuppressionSelector;
use crate::rule_selectors::UnresolvedRuleName;
use crate::rule_selectors::closest_rule_name;
use crate::rule_selectors::code_of_any_rule;
use crate::rule_selectors::selector_naming;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DirectivePlacement {
    SameLine,
    NextLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LineRange {
    pub first: u32,
    pub last: u32,
}

impl LineRange {
    pub fn overlaps(self, other: Self) -> bool {
        self.first <= other.last && other.first <= self.last
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectiveSelector {
    pub selector: SuppressionSelector,
    pub written_at: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuppressionDirective {
    pub comment: Span,
    pub placement: DirectivePlacement,
    pub lines: LineRange,
    pub selectors: Vec<DirectiveSelector>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectiveDefect {
    EmptyReason,
    UnclosedBracket,
    TextAfterBracket {
        text: String,
        span: Span,
    },
    UnknownCommand {
        command: String,
    },
    SameLineFormAloneOnLine {
        command: String,
    },
    NextLineFormAfterContent {
        command: String,
    },
    NextLineFormBeforeNoDeclaration {
        command: String,
    },
    NoSelector,
    UnknownRule {
        name: String,
        closest: Option<RuleId>,
    },
    UnknownCode {
        rule: RuleId,
        code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidDirective {
    pub comment: Span,
    pub defect: DirectiveDefect,
}

impl InvalidDirective {
    pub fn defect_span(&self) -> Span {
        match &self.defect {
            DirectiveDefect::TextAfterBracket { span, .. } => *span,
            DirectiveDefect::EmptyReason
            | DirectiveDefect::UnclosedBracket
            | DirectiveDefect::UnknownCommand { .. }
            | DirectiveDefect::SameLineFormAloneOnLine { .. }
            | DirectiveDefect::NextLineFormAfterContent { .. }
            | DirectiveDefect::NextLineFormBeforeNoDeclaration { .. }
            | DirectiveDefect::NoSelector
            | DirectiveDefect::UnknownRule { .. }
            | DirectiveDefect::UnknownCode { .. } => self.comment,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocumentDirectives {
    pub directives: Vec<SuppressionDirective>,
    pub invalid: Vec<InvalidDirective>,
}

const SAME_LINE_COMMANDS: [&str; 3] = ["actionlint:ignore", "actionlint-ignore", "ignore"];
const NEXT_LINE_COMMANDS: [&str; 3] = [
    "actionlint:ignore-next-line",
    "actionlint-ignore-next-line",
    "ignore-next-line",
];
const BARE_COMMAND: &str = "ignore";
const BRACKET_PREFIX: &str = "ignore[";
const REASON_SEPARATOR: &str = " -- ";

/// The directive grammar follows `ParseInlineSuppressions` of the Go implementation and its
/// documentation.
///
/// - `ParseInlineSuppressions`: [`inline.go`, line 67][parser]
/// - the documentation: [`docs/config.md`, line 600][documentation]
///
/// [parser]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/results/suppression/inline.go#L67
/// [documentation]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L600
pub fn directives_of(
    document: &ProjectDocument,
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
) -> DocumentDirectives {
    directives_with_the_lines_of_scalars(
        document,
        rules,
        legacy_rule_names,
        LastLinesOfMultiLineScalars::of,
    )
}

fn directives_with_the_lines_of_scalars(
    document: &ProjectDocument,
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
    read_lines_of_scalars: impl Fn(&ProjectDocument) -> LastLinesOfMultiLineScalars,
) -> DocumentDirectives {
    let mut found = DocumentDirectives::default();
    let lines_of_scalars = OnceCell::new();
    let last_line_from = |line| {
        lines_of_scalars
            .get_or_init(|| read_lines_of_scalars(document))
            .last_line_from(line)
    };
    for comment in &document.layout().yaml_stream.comments {
        let Some(untrimmed) = document.source().slice(comment.text_span) else {
            continue;
        };
        let text = untrimmed.trim();
        if !looks_like_directive(text) || reads_as_prose(text, rules, legacy_rule_names) {
            continue;
        }
        let leading_whitespace = untrimmed.len() - untrimmed.trim_start().len();
        let text_start = comment.text_span.start().to_usize() + leading_whitespace;
        match parse_directive(
            document,
            last_line_from,
            comment,
            (text, text_start),
            rules,
            legacy_rule_names,
        ) {
            Ok(directive) => found.directives.push(directive),
            Err(defect) => found.invalid.push(InvalidDirective {
                comment: comment.span,
                defect,
            }),
        }
    }
    found
}

fn first_word(text: &str) -> &str {
    text.split([' ', '\t', '[']).next().unwrap_or(text)
}

fn looks_like_directive(text: &str) -> bool {
    let word = first_word(text);
    text.starts_with("actionlint:")
        || text.starts_with("actionlint-ignore")
        || word == BARE_COMMAND
        || word == "ignore-next-line"
}

fn reads_as_prose(
    text: &str,
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
) -> bool {
    let mut words = text.split_whitespace();
    if words.next() != Some(BARE_COMMAND) {
        return false;
    }
    let Some(selector) = words.next() else {
        return true;
    };
    let first = selector.split(',').next().unwrap_or(selector);
    matches!(
        parse_selector(first, rules, legacy_rule_names),
        Ok(SuppressionSelector::CodeOfAnyRule { .. })
            | Err(DirectiveDefect::EmptyReason
                | DirectiveDefect::UnclosedBracket
                | DirectiveDefect::TextAfterBracket { .. }
                | DirectiveDefect::UnknownCommand { .. }
                | DirectiveDefect::SameLineFormAloneOnLine { .. }
                | DirectiveDefect::NextLineFormAfterContent { .. }
                | DirectiveDefect::NextLineFormBeforeNoDeclaration { .. }
                | DirectiveDefect::NoSelector
                | DirectiveDefect::UnknownRule { .. })
    )
}

fn words_with_offsets(text: &str) -> Vec<(usize, &str)> {
    let mut words = Vec::new();
    let mut start = None;
    for (offset, character) in text.char_indices().chain([(text.len(), ' ')]) {
        match (start, character.is_whitespace()) {
            (Some(word_start), true) => {
                words.push((word_start, &text[word_start..offset]));
                start = None;
            }
            (None, false) => start = Some(offset),
            (Some(_), false) | (None, true) => {}
        }
    }
    words
}

fn span_of_bytes(start: usize, length: usize) -> Option<Span> {
    Span::new(
        ByteOffset::from_usize(start)?,
        ByteOffset::from_usize(start + length)?,
    )
}

fn parse_directive(
    document: &ProjectDocument,
    last_line_from: impl Fn(u32) -> u32,
    comment: &Comment,
    (text, text_start): (&str, usize),
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
) -> Result<SuppressionDirective, DirectiveDefect> {
    let (declaration, reason) = match text.split_once(REASON_SEPARATOR) {
        Some((declaration, reason)) => (declaration, Some(reason.trim())),
        None => match text.strip_suffix(" --") {
            Some(declaration) => (declaration, Some("")),
            None => (text, None),
        },
    };
    if reason == Some("") {
        return Err(DirectiveDefect::EmptyReason);
    }
    let (command, selectors, selectors_offset) = if let Some(inside) =
        declaration.strip_prefix(BRACKET_PREFIX)
    {
        let Some((content, after)) = inside.split_once(']') else {
            return Err(DirectiveDefect::UnclosedBracket);
        };
        if content.contains('[') {
            return Err(DirectiveDefect::UnclosedBracket);
        }
        let trailing = after.trim();
        if !trailing.is_empty() {
            let offset =
                BRACKET_PREFIX.len() + content.len() + 1 + after.len() - after.trim_start().len();
            return Err(DirectiveDefect::TextAfterBracket {
                text: trailing.to_owned(),
                span: span_of_bytes(text_start + offset, trailing.len()).unwrap_or(comment.span),
            });
        }
        (BARE_COMMAND, content, BRACKET_PREFIX.len())
    } else {
        match declaration.split_once([' ', '\t']) {
            Some((command, selectors)) => (command, selectors, command.len() + 1),
            None => (declaration, "", declaration.len()),
        }
    };
    let placement = if SAME_LINE_COMMANDS.contains(&command) {
        DirectivePlacement::SameLine
    } else if NEXT_LINE_COMMANDS.contains(&command) {
        DirectivePlacement::NextLine
    } else {
        return Err(DirectiveDefect::UnknownCommand {
            command: command.to_owned(),
        });
    };
    let target = match (placement, comment.placement) {
        (DirectivePlacement::SameLine, CommentPlacement::TrailingContent) => comment.one_based_line,
        (DirectivePlacement::SameLine, CommentPlacement::AloneOnLine) => {
            return Err(DirectiveDefect::SameLineFormAloneOnLine {
                command: command.to_owned(),
            });
        }
        (DirectivePlacement::NextLine, CommentPlacement::TrailingContent) => {
            return Err(DirectiveDefect::NextLineFormAfterContent {
                command: command.to_owned(),
            });
        }
        (DirectivePlacement::NextLine, CommentPlacement::AloneOnLine) => {
            let next = comment.one_based_line.saturating_add(1);
            if !line_holds_declaration(document, next) {
                return Err(DirectiveDefect::NextLineFormBeforeNoDeclaration {
                    command: command.to_owned(),
                });
            }
            next
        }
    };
    let mut parsed: Vec<DirectiveSelector> = Vec::new();
    let mut group_offset = text_start + selectors_offset;
    for group in selectors.split(',') {
        let names = words_with_offsets(group);
        if names.is_empty() {
            return Err(DirectiveDefect::NoSelector);
        }
        for (name_offset, name) in names {
            let selector = parse_selector(name, rules, legacy_rule_names)?;
            let written_at = span_of_bytes(group_offset + name_offset, name.len());
            match parsed.iter_mut().find(|known| known.selector == selector) {
                Some(known) => known.written_at.extend(written_at),
                None => parsed.push(DirectiveSelector {
                    selector,
                    written_at: written_at.into_iter().collect(),
                }),
            }
        }
        group_offset += group.len() + 1;
    }
    Ok(SuppressionDirective {
        comment: comment.span,
        placement,
        lines: LineRange {
            first: target,
            last: last_line_from(target),
        },
        selectors: parsed,
        reason: reason.map(str::to_owned),
    })
}

/// A bare word that names no rule selects a diagnostic code of any rule, and a bare `ignore`
/// before such a word reads as prose, as in the Go implementation.
///
/// - `ParseSelector`: [`inline.go`, lines 58 to 67][parse-selector]
/// - the prose check: [`inline.go`, line 88][prose]
///
/// [parse-selector]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/results/suppression/inline.go#L58-L67
/// [prose]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/results/suppression/inline.go#L88
fn parse_selector(
    name: &str,
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
) -> Result<SuppressionSelector, DirectiveDefect> {
    match selector_naming(name, rules, legacy_rule_names) {
        Ok(selector) => Ok(selector),
        Err(UnresolvedRuleName::UnknownCode { rule, code }) => {
            Err(DirectiveDefect::UnknownCode { rule, code })
        }
        Err(UnresolvedRuleName::UnknownRule { .. }) => code_of_any_rule(name, rules)
            .ok_or_else(|| unknown_rule(name, rules, legacy_rule_names)),
    }
}

fn unknown_rule(
    name: &str,
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
) -> DirectiveDefect {
    let rule_part = name.split('/').next().unwrap_or(name);
    DirectiveDefect::UnknownRule {
        name: rule_part.to_owned(),
        closest: closest_rule_name(rule_part, rules, legacy_rule_names),
    }
}

fn line_holds_declaration(document: &ProjectDocument, one_based_line: u32) -> bool {
    let source = document.source();
    let Some(text) = source
        .line_span(one_based_line)
        .and_then(|span| source.slice(span))
    else {
        return false;
    };
    let content = text.trim();
    !content.is_empty() && !content.starts_with('#')
}

pub(crate) fn line_of(document: &ProjectDocument, offset: ByteOffset) -> u32 {
    document
        .source()
        .line_column(offset, ColumnUnit::Utf8Bytes)
        .map_or(0, |position: LineColumn| position.one_based_line)
}

/// The last line with content of the multi-line scalars that start on each line.
struct LastLinesOfMultiLineScalars {
    by_first_line: HashMap<u32, u32>,
}

impl LastLinesOfMultiLineScalars {
    fn of(document: &ProjectDocument) -> Self {
        let mut by_first_line = HashMap::new();
        for scalar in &document.layout().multi_line_scalars {
            let Some(last) = last_line_with_content(document, *scalar) else {
                continue;
            };
            by_first_line
                .entry(line_of(document, scalar.start()))
                .and_modify(|known: &mut u32| *known = last.max(*known))
                .or_insert(last);
        }
        Self { by_first_line }
    }

    /// The last line that a value on `line` reaches.
    fn last_line_from(&self, line: u32) -> u32 {
        self.by_first_line
            .get(&line)
            .copied()
            .unwrap_or(line)
            .max(line)
    }
}

fn last_line_with_content(document: &ProjectDocument, scalar: Span) -> Option<u32> {
    let text = document.source().slice(scalar)?;
    let content_end = u32::try_from(text.trim_end().len()).ok()?;
    Some(line_of(
        document,
        ByteOffset::new(scalar.start().to_u32().checked_add(content_end)?),
    ))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use actionlint_project_model::DocumentRole;
    use actionlint_project_model::ProjectBuilder;
    use actionlint_workflow_documents::model::DocumentKind;

    use super::*;
    use crate::suppression::suppression_policy_rule_declarations;

    #[test]
    fn the_directives_of_a_file_share_one_reading_of_its_multi_line_scalars() {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "ci.yml",
                include_str!("fixtures/three-directives-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let project = builder.build();
        let reading_count = Cell::new(0);
        let found = directives_with_the_lines_of_scalars(
            &project.documents()[0],
            &suppression_policy_rule_declarations().unwrap(),
            LegacyRuleNames::default(),
            |document| {
                reading_count.set(reading_count.get() + 1);
                LastLinesOfMultiLineScalars::of(document)
            },
        );
        similar_asserts::assert_eq!(actual: found.invalid, expected: []);
        let line_counts: Vec<u32> = found
            .directives
            .iter()
            .map(|directive| directive.lines.last - directive.lines.first + 1)
            .collect();
        similar_asserts::assert_eq!(actual: line_counts, expected: [3, 1, 1]);
        similar_asserts::assert_eq!(actual: reading_count.get(), expected: 1);
    }
}
