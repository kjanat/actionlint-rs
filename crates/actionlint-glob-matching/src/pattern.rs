#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterPatternKind {
    GitReferenceName,
    RepositoryFilePath,
    WorkflowName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterPatternPolarity {
    Inclusion,
    Exclusion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Repetition {
    ExactlyOnce,
    ZeroOrOnce,
    OneOrMore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LiteralCharacter {
    pub character: char,
    pub escaped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CharacterRange {
    pub first: char,
    pub last: char,
}

impl CharacterRange {
    pub fn contains(self, character: char) -> bool {
        self.first <= character && character <= self.last
    }

    pub fn is_single_character(self) -> bool {
        self.first == self.last
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CharacterClass {
    pub negated: bool,
    pub members: Vec<CharacterRange>,
}

impl CharacterClass {
    pub fn contains(&self, character: char) -> bool {
        self.members.iter().any(|member| member.contains(character)) != self.negated
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepeatedAtom<Atom> {
    pub atom: Atom,
    pub repetition: Repetition,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PatternElement {
    Literal(RepeatedAtom<LiteralCharacter>),
    Class(RepeatedAtom<CharacterClass>),
    SingleSegmentWildcard,
    AnyCharacterWildcard,
    LeadingDirectoriesWildcard,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FilterPattern {
    polarity: FilterPatternPolarity,
    elements: Vec<PatternElement>,
}

impl FilterPattern {
    pub(crate) fn new(polarity: FilterPatternPolarity, elements: Vec<PatternElement>) -> Self {
        Self { polarity, elements }
    }

    pub fn polarity(&self) -> FilterPatternPolarity {
        self.polarity
    }

    pub fn elements(&self) -> &[PatternElement] {
        &self.elements
    }
}
