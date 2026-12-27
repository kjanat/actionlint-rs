use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;

use crate::glob::kind_rules::report_git_reference_name_problems;
use crate::glob::kind_rules::report_repository_file_path_problems;
use crate::glob::kind_rules::report_single_character_classes;
use crate::glob::pattern::CharacterClass;
use crate::glob::pattern::CharacterRange;
use crate::glob::pattern::FilterPattern;
use crate::glob::pattern::FilterPatternKind;
use crate::glob::pattern::FilterPatternPolarity;
use crate::glob::pattern::LiteralCharacter;
use crate::glob::pattern::PatternElement;
use crate::glob::pattern::RepeatedAtom;
use crate::glob::pattern::Repetition;
use crate::glob::problem::FilterPatternProblem;
use crate::glob::problem::FilterPatternProblemKind;
use crate::glob::problem::FilterPatternProblems;

const ESCAPABLE_CHARACTERS: &str = "[]?*+\\!";

pub(crate) struct ParsedElement {
    pub(crate) element: PatternElement,
    pub(crate) column: usize,
    pub(crate) single_character_class_closing_column: Option<usize>,
}

impl ParsedElement {
    pub(crate) fn required_literal(&self) -> Option<char> {
        match &self.element {
            PatternElement::Literal(literal) if literal.repetition != Repetition::ZeroOrOnce => {
                Some(literal.atom.character)
            }
            PatternElement::Literal(_)
            | PatternElement::Class(_)
            | PatternElement::SingleSegmentWildcard
            | PatternElement::AnyCharacterWildcard => None,
        }
    }

    pub(crate) fn exact_literal(&self) -> Option<char> {
        match &self.element {
            PatternElement::Literal(literal) if literal.repetition == Repetition::ExactlyOnce => {
                Some(literal.atom.character)
            }
            PatternElement::Literal(_)
            | PatternElement::Class(_)
            | PatternElement::SingleSegmentWildcard
            | PatternElement::AnyCharacterWildcard => None,
        }
    }

    pub(crate) fn separates_segments(&self) -> bool {
        self.required_literal() == Some('/')
    }
}

pub(crate) struct ParsedPattern {
    pub(crate) polarity: FilterPatternPolarity,
    pub(crate) elements: Vec<ParsedElement>,
}

struct PendingProblem {
    sort_offset: usize,
    column: usize,
    kind: FilterPatternProblemKind,
}

#[derive(Default)]
pub(crate) struct Problems {
    pending: Vec<PendingProblem>,
}

impl Problems {
    pub(crate) fn report(&mut self, column: usize, kind: FilterPatternProblemKind) {
        self.report_at(column, column, kind);
    }

    pub(crate) fn report_at(
        &mut self,
        sort_offset: usize,
        column: usize,
        kind: FilterPatternProblemKind,
    ) {
        self.pending.push(PendingProblem {
            sort_offset,
            column,
            kind,
        });
    }
}

struct LocatedCharacter {
    character: char,
    span: Span,
}

fn locate_characters(text: &str) -> Vec<LocatedCharacter> {
    text.char_indices()
        .map(|(start, character)| LocatedCharacter {
            character,
            span: Span::between_offsets_saturating(start, start + character.len_utf8()),
        })
        .collect()
}

struct Parser {
    characters: Vec<LocatedCharacter>,
    position: usize,
    pattern_body_start_position: usize,
    problems: Problems,
}

pub(crate) fn parse_filter_pattern(
    text: &str,
    kind: FilterPatternKind,
) -> Result<FilterPattern, FilterPatternProblems> {
    if text.is_empty() {
        return Err(FilterPatternProblems::single(FilterPatternProblem {
            span: Span::empty_at(ByteOffset::ZERO),
            kind: FilterPatternProblemKind::EmptyPattern,
        }));
    }
    let mut parser = Parser {
        characters: locate_characters(text),
        position: 0,
        pattern_body_start_position: 0,
        problems: Problems::default(),
    };
    let parsed = parser.parse();
    match kind {
        FilterPatternKind::GitReferenceName => {
            report_single_character_classes(&parsed, &mut parser.problems);
            report_git_reference_name_problems(&parsed, &mut parser.problems);
        }
        FilterPatternKind::RepositoryFilePath => {
            report_single_character_classes(&parsed, &mut parser.problems);
            report_repository_file_path_problems(&parsed, &mut parser.problems);
        }
        FilterPatternKind::WorkflowName => {}
    }
    let whole_pattern = Span::between_offsets_saturating(0, text.len());
    let Parser {
        characters,
        problems,
        ..
    } = parser;
    let mut pending = problems.pending;
    pending.sort_by_key(|problem| problem.sort_offset);
    let located: Vec<FilterPatternProblem> = pending
        .into_iter()
        .map(|problem| FilterPatternProblem {
            span: match problem.column.checked_sub(1) {
                Some(index) => characters
                    .get(index)
                    .map_or(whole_pattern, |located| located.span),
                None => whole_pattern,
            },
            kind: problem.kind,
        })
        .collect();
    match FilterPatternProblems::from_vec(located) {
        Some(problems) => Err(problems),
        None => Ok(FilterPattern::new(
            parsed.polarity,
            parsed
                .elements
                .into_iter()
                .map(|parsed| parsed.element)
                .collect(),
        )),
    }
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.characters
            .get(self.position)
            .map(|located| located.character)
    }

    fn next(&mut self) -> Option<(char, usize)> {
        let character = self.peek()?;
        self.position += 1;
        Some((character, self.position))
    }

    fn report_unexpected(&mut self, column: usize, kind: FilterPatternProblemKind) {
        self.problems.report(column, kind);
    }

    fn parse(&mut self) -> ParsedPattern {
        let mut polarity = FilterPatternPolarity::Inclusion;
        let mut elements: Vec<ParsedElement> = Vec::new();
        if self.peek() == Some('!') {
            polarity = FilterPatternPolarity::Exclusion;
            self.position = 1;
            self.pattern_body_start_position = 1;
            if self.characters.len() == 1 {
                self.report_unexpected(1, FilterPatternProblemKind::NothingAfterNegation);
                return ParsedPattern { polarity, elements };
            }
        }
        while let Some((character, column)) = self.next() {
            match character {
                '\\' => {
                    let escaped = self
                        .peek()
                        .filter(|escaped| ESCAPABLE_CHARACTERS.contains(*escaped));
                    match escaped {
                        Some(escaped) => {
                            let escaped_column = self.position + 1;
                            self.position += 1;
                            elements.push(literal_element(escaped, true, escaped_column));
                        }
                        None => elements.push(literal_element('\\', false, column)),
                    }
                }
                '?' => self.apply_repetition(
                    &mut elements,
                    Repetition::ZeroOrOnce,
                    FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter,
                    column,
                ),
                '+' => self.apply_repetition(
                    &mut elements,
                    Repetition::OneOrMore,
                    FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter,
                    column,
                ),
                '*' => {
                    let wildcard = self.parse_wildcard();
                    elements.push(ParsedElement {
                        element: wildcard,
                        column,
                        single_character_class_closing_column: None,
                    });
                }
                '[' => {
                    let (class, single_character_class_closing_column) =
                        self.parse_character_class();
                    elements.push(ParsedElement {
                        element: PatternElement::Class(RepeatedAtom {
                            atom: class,
                            repetition: Repetition::ExactlyOnce,
                        }),
                        column,
                        single_character_class_closing_column,
                    });
                }
                '\r' | '\n' => {
                    let mut reported = character;
                    if character == '\r' && self.peek() == Some('\n') {
                        self.position += 1;
                        reported = '\n';
                    }
                    self.problems.report_at(
                        column,
                        0,
                        FilterPatternProblemKind::LineBreakInPattern {
                            character: reported,
                        },
                    );
                }
                _ => elements.push(literal_element(character, false, column)),
            }
        }
        if elements.is_empty() && self.problems.pending.is_empty() {
            self.problems.report(
                self.characters.len(),
                FilterPatternProblemKind::PatternOfOnlyPlusMatchesNothing,
            );
        }
        ParsedPattern { polarity, elements }
    }

    fn apply_repetition(
        &mut self,
        elements: &mut Vec<ParsedElement>,
        repetition: Repetition,
        problem: FilterPatternProblemKind,
        column: usize,
    ) {
        let at_pattern_body_start =
            elements.is_empty() && column.checked_sub(1) == Some(self.pattern_body_start_position);
        if at_pattern_body_start {
            if repetition == Repetition::ZeroOrOnce {
                elements.push(ParsedElement {
                    element: PatternElement::AnyCharacterWildcard,
                    column,
                    single_character_class_closing_column: None,
                });
            }
            return;
        }
        if let Some(previous) = elements.last_mut() {
            match &mut previous.element {
                PatternElement::Literal(literal)
                    if literal.repetition == Repetition::ExactlyOnce =>
                {
                    literal.repetition = repetition;
                    return;
                }
                PatternElement::Class(class) if class.repetition == Repetition::ExactlyOnce => {
                    class.repetition = repetition;
                    return;
                }
                PatternElement::Literal(_)
                | PatternElement::Class(_)
                | PatternElement::SingleSegmentWildcard
                | PatternElement::AnyCharacterWildcard => {}
            }
        }
        self.report_unexpected(column, problem);
    }

    fn parse_wildcard(&mut self) -> PatternElement {
        if self.peek() != Some('*') {
            return PatternElement::SingleSegmentWildcard;
        }
        self.position += 1;
        if self.peek() == Some('/') {
            self.position += 1;
        }
        PatternElement::AnyCharacterWildcard
    }

    fn report_unterminated_class(&mut self) {
        self.report_unexpected(
            self.characters.len(),
            FilterPatternProblemKind::UnterminatedCharacterClass,
        );
    }

    fn parse_character_class(&mut self) -> (CharacterClass, Option<usize>) {
        let mut class = CharacterClass {
            negated: false,
            members: Vec::new(),
        };
        if self.peek() == Some('^') {
            self.position += 1;
            class.negated = true;
        }
        if self.peek() == Some(']') {
            self.position += 1;
            self.report_unexpected(self.position, FilterPatternProblemKind::EmptyCharacterClass);
            return (class, None);
        }
        loop {
            let Some((first, first_column)) = self.next() else {
                self.report_unterminated_class();
                return (class, None);
            };
            if first == ']' {
                let single_character_closing_column = match class.members.as_slice() {
                    [member] if !class.negated && member.is_single_character() => {
                        Some(first_column)
                    }
                    _ => None,
                };
                return (class, single_character_closing_column);
            }
            if self.peek() != Some('-') {
                if !first.is_ascii_alphanumeric() {
                    self.report_unexpected(
                        first_column,
                        FilterPatternProblemKind::InvalidCharacterClassMember { character: first },
                    );
                }
                class.members.push(CharacterRange { first, last: first });
                continue;
            }
            self.position += 1;
            let Some((last, last_column)) = self.next() else {
                self.report_unterminated_class();
                return (class, None);
            };
            if last == ']' {
                self.report_unexpected(last_column, FilterPatternProblemKind::MissingRangeEnd);
                return (class, None);
            }
            if !range_ends_share_character_kind(first, last) {
                self.report_unexpected(
                    last_column,
                    FilterPatternProblemKind::RangeEndsOfDifferentKinds { first, last },
                );
            } else if first > last {
                self.report_unexpected(
                    last_column,
                    FilterPatternProblemKind::ReversedRange { first, last },
                );
            }
            class.members.push(CharacterRange { first, last });
        }
    }
}

fn literal_element(character: char, escaped: bool, column: usize) -> ParsedElement {
    ParsedElement {
        element: PatternElement::Literal(RepeatedAtom {
            atom: LiteralCharacter { character, escaped },
            repetition: Repetition::ExactlyOnce,
        }),
        column,
        single_character_class_closing_column: None,
    }
}

fn range_ends_share_character_kind(first: char, last: char) -> bool {
    first.is_ascii_alphabetic() && last.is_ascii_alphabetic()
        || first.is_ascii_digit() && last.is_ascii_digit()
}
