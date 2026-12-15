use actionlint_diagnostic::{DiagnosticCode, RuleId};
use actionlint_project_model::ProjectDocument;
use actionlint_rule_api::RuleDeclaration;
use actionlint_source_text::{ByteOffset, ColumnUnit, LineColumn, Span};
use actionlint_yaml_syntax::{Comment, CommentPlacement};

use crate::go_rule_correspondence::{GO_RULE_CORRESPONDENCES, go_rule_selector};
use crate::rule_name_resolution::{UnresolvedRuleName, code_of_any_rule, selector_naming};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RuleCheck {
    WholeRule { rule: RuleId },
    OneCode { rule: RuleId, code: DiagnosticCode },
}

impl RuleCheck {
    pub fn rule(&self) -> &RuleId {
        match self {
            Self::WholeRule { rule } | Self::OneCode { rule, .. } => rule,
        }
    }

    pub fn selects(&self, rule: &RuleId, code: &DiagnosticCode) -> bool {
        match self {
            Self::WholeRule { rule: selected } => selected == rule,
            Self::OneCode {
                rule: selected,
                code: selected_code,
            } => selected == rule && selected_code == code,
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::OneCode { rule, code },
                Self::OneCode {
                    rule: other_rule,
                    code: other_code,
                },
            ) => rule == other_rule && code == other_code,
            (Self::WholeRule { .. } | Self::OneCode { .. }, _) => self.rule() == other.rule(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SuppressionSelector {
    WholeRule {
        rule: RuleId,
    },
    OneCode {
        rule: RuleId,
        code: DiagnosticCode,
    },
    GoRule {
        go_rule: String,
        checks: Vec<RuleCheck>,
    },
    GoCode {
        go_rule: String,
        go_code: String,
        checks: Vec<RuleCheck>,
    },
    CodeOfAnyRule {
        code: DiagnosticCode,
        declaring_rules: Vec<RuleId>,
    },
}

impl SuppressionSelector {
    pub fn rules(&self) -> Vec<&RuleId> {
        match self {
            Self::WholeRule { rule } | Self::OneCode { rule, .. } => vec![rule],
            Self::GoRule { checks, .. } | Self::GoCode { checks, .. } => {
                checks.iter().map(RuleCheck::rule).collect()
            }
            Self::CodeOfAnyRule {
                declaring_rules, ..
            } => declaring_rules.iter().collect(),
        }
    }

    pub fn checks(&self) -> Vec<RuleCheck> {
        match self {
            Self::WholeRule { rule } => vec![RuleCheck::WholeRule { rule: rule.clone() }],
            Self::OneCode { rule, code } => vec![RuleCheck::OneCode {
                rule: rule.clone(),
                code: code.clone(),
            }],
            Self::GoRule { checks, .. } | Self::GoCode { checks, .. } => checks.clone(),
            Self::CodeOfAnyRule {
                code,
                declaring_rules,
            } => declaring_rules
                .iter()
                .map(|rule| RuleCheck::OneCode {
                    rule: rule.clone(),
                    code: code.clone(),
                })
                .collect(),
        }
    }

    pub fn selects(&self, rule: &RuleId, code: &DiagnosticCode) -> bool {
        match self {
            Self::WholeRule { rule: selected } => selected == rule,
            Self::OneCode {
                rule: selected,
                code: selected_code,
            } => selected == rule && selected_code == code,
            Self::GoRule { checks, .. } | Self::GoCode { checks, .. } => {
                checks.iter().any(|check| check.selects(rule, code))
            }
            Self::CodeOfAnyRule {
                code: selected_code,
                declaring_rules,
            } => selected_code == code && declaring_rules.contains(rule),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::WholeRule { rule } => rule.to_string(),
            Self::OneCode { rule, code } => format!("{rule}/{code}"),
            Self::GoRule { go_rule, .. } => go_rule.clone(),
            Self::GoCode {
                go_rule, go_code, ..
            } => format!("{go_rule}/{go_code}"),
            Self::CodeOfAnyRule { code, .. } => code.to_string(),
        }
    }
}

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
pub fn directives_of(document: &ProjectDocument, rules: &[RuleDeclaration]) -> DocumentDirectives {
    let mut found = DocumentDirectives::default();
    let layout = document.layout();
    for comment in &layout.comments {
        let Some(untrimmed) = document.source().slice(comment.text_span) else {
            continue;
        };
        let text = untrimmed.trim();
        if !looks_like_directive(text) || reads_as_prose(text, rules) {
            continue;
        }
        let leading_whitespace = untrimmed.len() - untrimmed.trim_start().len();
        let text_start = comment.text_span.start().to_usize() + leading_whitespace;
        match parse_directive(document, comment, (text, text_start), rules) {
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

fn reads_as_prose(text: &str, rules: &[RuleDeclaration]) -> bool {
    let mut words = text.split_whitespace();
    if words.next() != Some(BARE_COMMAND) {
        return false;
    }
    let Some(selector) = words.next() else {
        return true;
    };
    let first = selector.split(',').next().unwrap_or(selector);
    matches!(
        parse_selector(first, rules),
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
    comment: &Comment,
    (text, text_start): (&str, usize),
    rules: &[RuleDeclaration],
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
            let selector = parse_selector(name, rules)?;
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
        lines: lines_covered_from(document, target),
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
) -> Result<SuppressionSelector, DirectiveDefect> {
    match selector_naming(name, rules) {
        Ok(selector) => Ok(selector),
        Err(UnresolvedRuleName::UnknownCode { rule, code }) => {
            Err(DirectiveDefect::UnknownCode { rule, code })
        }
        Err(UnresolvedRuleName::UnknownRule { .. }) => {
            code_of_any_rule(name, rules).ok_or_else(|| unknown_rule(name, rules))
        }
    }
}

fn unknown_rule(name: &str, rules: &[RuleDeclaration]) -> DirectiveDefect {
    let rule_part = name.split('/').next().unwrap_or(name);
    let go_rules = GO_RULE_CORRESPONDENCES
        .iter()
        .filter(|correspondence| go_rule_selector(correspondence.go_rule, rules).is_some())
        .filter_map(|correspondence| RuleId::new(correspondence.go_rule).ok());
    let closest = rules
        .iter()
        .map(|declaration| declaration.id().clone())
        .chain(go_rules)
        .map(|id| (edit_distance(rule_part, id.as_str()), id))
        .filter(|(distance, _)| *distance <= 2)
        .min()
        .map(|(_, id)| id);
    DirectiveDefect::UnknownRule {
        name: rule_part.to_owned(),
        closest,
    }
}

fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (row, left_character) in left.chars().enumerate() {
        let mut current = vec![row + 1];
        for (column, right_character) in right.iter().enumerate() {
            let substitution = previous[column] + usize::from(left_character != *right_character);
            let deletion = previous[column + 1] + 1;
            let insertion = current[column] + 1;
            current.push(substitution.min(deletion).min(insertion));
        }
        previous = current;
    }
    previous[right.len()]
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

fn lines_covered_from(document: &ProjectDocument, target: u32) -> LineRange {
    let last = document
        .layout()
        .multi_line_scalars
        .iter()
        .filter(|scalar| line_of(document, scalar.start()) == target)
        .filter_map(|scalar| {
            let text = document.source().slice(*scalar)?;
            let content_end = u32::try_from(text.trim_end().len()).ok()?;
            Some(line_of(
                document,
                ByteOffset::new(scalar.start().to_u32().checked_add(content_end)?),
            ))
        })
        .max()
        .unwrap_or(target);
    LineRange {
        first: target,
        last: last.max(target),
    }
}
