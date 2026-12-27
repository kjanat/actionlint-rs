use crate::glob::parser::ParsedElement;
use crate::glob::parser::ParsedPattern;
use crate::glob::parser::Problems;
use crate::glob::pattern::PatternElement;
use crate::glob::problem::FilterPatternProblemKind;
use crate::glob::problem::GitReferenceNameViolation;

struct PatternSegment<'pattern> {
    elements: Vec<&'pattern ParsedElement>,
    opening_separator_column: usize,
    closing_separator_column: usize,
}

impl<'pattern> PatternSegment<'pattern> {
    fn opened_at(opening_separator_column: usize) -> Self {
        Self {
            elements: Vec::new(),
            opening_separator_column,
            closing_separator_column: 0,
        }
    }

    fn exact_literal_text(&self) -> Option<String> {
        self.elements
            .iter()
            .map(|element| element.exact_literal())
            .collect()
    }

    fn column_of_exact_literal_suffix(&self, suffix: &str) -> Option<usize> {
        let suffix_length = suffix.chars().count();
        let tail_start = self.elements.len().checked_sub(suffix_length)?;
        let tail = &self.elements[tail_start..];
        let matches_suffix = tail
            .iter()
            .zip(suffix.chars())
            .all(|(element, expected)| element.exact_literal() == Some(expected));
        if matches_suffix {
            tail.first().map(|element| element.column)
        } else {
            None
        }
    }
}

fn segments_of(pattern: &ParsedPattern) -> Vec<PatternSegment<'_>> {
    let mut segments = Vec::new();
    let mut current = PatternSegment::opened_at(0);
    for element in &pattern.elements {
        if element.separates_segments() {
            current.closing_separator_column = element.column;
            segments.push(std::mem::replace(
                &mut current,
                PatternSegment::opened_at(element.column),
            ));
            continue;
        }
        current.elements.push(element);
    }
    segments.push(current);
    segments
}

enum EmptySegmentPosition {
    Leading,
    Consecutive,
    Trailing,
}

fn empty_segments(segments: &[PatternSegment<'_>]) -> Vec<(EmptySegmentPosition, usize)> {
    let mut found = Vec::new();
    for (index, segment) in segments.iter().enumerate() {
        let only_unopened_segment = segments.len() == 1 && segment.opening_separator_column == 0;
        if !segment.elements.is_empty() || only_unopened_segment {
            continue;
        }
        if index == 0 && segment.opening_separator_column == 0 {
            found.push((
                EmptySegmentPosition::Leading,
                segment.closing_separator_column,
            ));
        } else if index == segments.len() - 1 {
            found.push((
                EmptySegmentPosition::Trailing,
                segment.opening_separator_column,
            ));
        } else {
            found.push((
                EmptySegmentPosition::Consecutive,
                segment.closing_separator_column,
            ));
        }
    }
    found
}

pub(crate) fn report_single_character_classes(pattern: &ParsedPattern, problems: &mut Problems) {
    for element in &pattern.elements {
        if let Some(column) = element.single_character_class_closing_column {
            problems.report(column, FilterPatternProblemKind::SingleCharacterClass);
        }
    }
}

pub(crate) fn report_repository_file_path_problems(
    pattern: &ParsedPattern,
    problems: &mut Problems,
) {
    let edges = [pattern.elements.first(), pattern.elements.last()];
    for element in edges.into_iter().flatten() {
        let is_unescaped_space = match &element.element {
            PatternElement::Literal(literal) => {
                !literal.atom.escaped && literal.atom.character.is_whitespace()
            }
            PatternElement::Class(_)
            | PatternElement::SingleSegmentWildcard
            | PatternElement::AnyCharacterWildcard => false,
        };
        if is_unescaped_space {
            problems.report_at(
                element.column,
                0,
                FilterPatternProblemKind::LeadingOrTrailingSpace,
            );
            break;
        }
    }
    let segments = segments_of(pattern);
    for (position, column) in empty_segments(&segments) {
        let kind = match position {
            EmptySegmentPosition::Leading => FilterPatternProblemKind::LeadingSlash,
            EmptySegmentPosition::Consecutive => FilterPatternProblemKind::ConsecutiveSlashes,
            EmptySegmentPosition::Trailing => FilterPatternProblemKind::TrailingSlash,
        };
        problems.report(column, kind);
    }
    for segment in &segments {
        let is_dot_segment = matches!(segment.exact_literal_text().as_deref(), Some("." | ".."));
        if let (true, Some(first)) = (is_dot_segment, segment.elements.first()) {
            problems.report(first.column, FilterPatternProblemKind::DotSegment);
        }
    }
}

fn report_invalid_character(
    problems: &mut Problems,
    column: usize,
    character: char,
    violation: GitReferenceNameViolation,
) {
    problems.report(
        column,
        FilterPatternProblemKind::InvalidGitReferenceNameCharacter {
            character,
            violation,
        },
    );
}

pub(crate) fn report_git_reference_name_problems(pattern: &ParsedPattern, problems: &mut Problems) {
    for (index, element) in pattern.elements.iter().enumerate() {
        let PatternElement::Literal(literal) = &element.element else {
            continue;
        };
        let character = literal.atom.character;
        let escaped = literal.atom.escaped;
        let violation = if !escaped && character == '\\' {
            Some(GitReferenceNameViolation::UnescapableBackslash)
        } else if escaped && "[?*".contains(character) || !escaped && " \t~^:".contains(character) {
            Some(GitReferenceNameViolation::ForbiddenCharacter)
        } else if character == '\\' {
            Some(GitReferenceNameViolation::EscapedBackslash)
        } else if u32::from(character) < 0x20 || u32::from(character) == 0x7f {
            Some(GitReferenceNameViolation::ControlCharacter)
        } else {
            None
        };
        if let Some(violation) = violation {
            report_invalid_character(problems, element.column, character, violation);
        }
        let Some(previous) = index.checked_sub(1).and_then(|at| pattern.elements.get(at)) else {
            continue;
        };
        if let (Some(previous_character), Some(current_character)) =
            (previous.required_literal(), element.required_literal())
        {
            match (previous_character, current_character) {
                ('.', '.') => report_invalid_character(
                    problems,
                    element.column,
                    '.',
                    GitReferenceNameViolation::ConsecutiveDots,
                ),
                ('@', '{') => report_invalid_character(
                    problems,
                    element.column,
                    '{',
                    GitReferenceNameViolation::AtBrace,
                ),
                _ => {}
            }
        }
    }
    let segments = segments_of(pattern);
    for (position, column) in empty_segments(&segments) {
        let violation = match position {
            EmptySegmentPosition::Leading => GitReferenceNameViolation::LeadingSlash,
            EmptySegmentPosition::Consecutive => GitReferenceNameViolation::ConsecutiveSlashes,
            EmptySegmentPosition::Trailing => GitReferenceNameViolation::TrailingSlashOrDot,
        };
        report_invalid_character(problems, column, '/', violation);
    }
    for segment in &segments {
        let Some(first) = segment.elements.first() else {
            continue;
        };
        if first.required_literal() == Some('.') {
            report_invalid_character(
                problems,
                first.column,
                '.',
                GitReferenceNameViolation::ComponentStartsWithDot,
            );
        }
        if let Some(column) = segment.column_of_exact_literal_suffix(".lock") {
            report_invalid_character(
                problems,
                column,
                '.',
                GitReferenceNameViolation::ComponentEndsWithLock,
            );
        }
    }
    if let Some(last) = pattern.elements.last()
        && last.required_literal() == Some('.')
    {
        report_invalid_character(
            problems,
            last.column,
            '.',
            GitReferenceNameViolation::TrailingSlashOrDot,
        );
    }
}
