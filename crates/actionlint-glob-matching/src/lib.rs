mod kind_rules;
mod list;
mod matcher;
mod parser;
mod pattern;
mod problem;

#[cfg(test)]
mod tests;

pub use list::FilterPatternList;
pub use pattern::{
    CharacterClass, CharacterRange, FilterPattern, FilterPatternKind, FilterPatternPolarity,
    LiteralCharacter, PatternElement, RepeatedAtom, Repetition,
};
pub use problem::{
    FilterPatternProblem, FilterPatternProblemKind, FilterPatternProblems,
    GitReferenceNameViolation,
};

pub fn parse_filter_pattern(
    text: &str,
    kind: FilterPatternKind,
) -> Result<FilterPattern, FilterPatternProblems> {
    parser::parse_filter_pattern(text, kind)
}
