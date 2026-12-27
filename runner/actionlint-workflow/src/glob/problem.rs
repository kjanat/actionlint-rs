use actionlint_diagnostics::source_text::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitReferenceNameViolation {
    UnescapableBackslash,
    ForbiddenCharacter,
    EscapedBackslash,
    ControlCharacter,
    ConsecutiveDots,
    AtBrace,
    LeadingSlash,
    ConsecutiveSlashes,
    TrailingSlashOrDot,
    ComponentStartsWithDot,
    ComponentEndsWithLock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterPatternProblemKind {
    EmptyPattern,
    NothingAfterNegation,
    ZeroOrOnceWithoutPrecedingCharacter,
    OneOrMoreWithoutPrecedingCharacter,
    PatternOfOnlyPlusMatchesNothing,
    LineBreakInPattern {
        character: char,
    },
    EmptyCharacterClass,
    UnterminatedCharacterClass,
    InvalidCharacterClassMember {
        character: char,
    },
    MissingRangeEnd,
    RangeEndsOfDifferentKinds {
        first: char,
        last: char,
    },
    ReversedRange {
        first: char,
        last: char,
    },
    SingleCharacterClass,
    InvalidGitReferenceNameCharacter {
        character: char,
        violation: GitReferenceNameViolation,
    },
    LeadingOrTrailingSpace,
    DotSegment,
    LeadingSlash,
    ConsecutiveSlashes,
    TrailingSlash,
}

impl FilterPatternProblemKind {
    /// Whether the pattern has a syntax defect, such as `[]`, `[1-]` or `*+`.
    ///
    /// GitHub rejects a workflow file with such a pattern. It also rejects an
    /// [empty pattern](Self::EmptyPattern), as an empty string, and this method returns `false`
    /// for that kind.
    pub fn breaks_the_filter_pattern_syntax(self) -> bool {
        match self {
            Self::ZeroOrOnceWithoutPrecedingCharacter
            | Self::OneOrMoreWithoutPrecedingCharacter
            | Self::EmptyCharacterClass
            | Self::UnterminatedCharacterClass
            | Self::InvalidCharacterClassMember { .. }
            | Self::MissingRangeEnd
            | Self::RangeEndsOfDifferentKinds { .. }
            | Self::ReversedRange { .. } => true,
            Self::EmptyPattern
            | Self::NothingAfterNegation
            | Self::PatternOfOnlyPlusMatchesNothing
            | Self::LineBreakInPattern { .. }
            | Self::SingleCharacterClass
            | Self::InvalidGitReferenceNameCharacter { .. }
            | Self::LeadingOrTrailingSpace
            | Self::DotSegment
            | Self::LeadingSlash
            | Self::ConsecutiveSlashes
            | Self::TrailingSlash => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FilterPatternProblem {
    pub span: Span,
    pub kind: FilterPatternProblemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterPatternProblems {
    first: FilterPatternProblem,
    rest: Vec<FilterPatternProblem>,
}

impl FilterPatternProblems {
    pub(crate) fn from_vec(problems: Vec<FilterPatternProblem>) -> Option<Self> {
        let mut problems = problems.into_iter();
        let first = problems.next()?;
        Some(Self {
            first,
            rest: problems.collect(),
        })
    }

    pub(crate) fn single(problem: FilterPatternProblem) -> Self {
        Self {
            first: problem,
            rest: Vec::new(),
        }
    }

    pub fn first(&self) -> &FilterPatternProblem {
        &self.first
    }

    pub fn iter(&self) -> impl Iterator<Item = &FilterPatternProblem> {
        std::iter::once(&self.first).chain(self.rest.iter())
    }

    pub fn into_vec(self) -> Vec<FilterPatternProblem> {
        let mut problems = Vec::with_capacity(1 + self.rest.len());
        problems.push(self.first);
        problems.extend(self.rest);
        problems
    }
}

impl IntoIterator for FilterPatternProblems {
    type Item = FilterPatternProblem;
    type IntoIter = std::vec::IntoIter<FilterPatternProblem>;

    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl<'problems> IntoIterator for &'problems FilterPatternProblems {
    type Item = &'problems FilterPatternProblem;
    type IntoIter = std::iter::Chain<
        std::iter::Once<&'problems FilterPatternProblem>,
        std::slice::Iter<'problems, FilterPatternProblem>,
    >;

    fn into_iter(self) -> Self::IntoIter {
        std::iter::once(&self.first).chain(self.rest.iter())
    }
}
