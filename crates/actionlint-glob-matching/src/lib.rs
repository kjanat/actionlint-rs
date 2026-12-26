mod kind_rules;
mod list;
mod matcher;
mod parser;
mod pattern;
mod problem;
mod runner_label_pattern;

#[cfg(test)]
mod tests;

pub use list::FilterPatternList;
pub use pattern::CharacterClass;
pub use pattern::CharacterRange;
pub use pattern::FilterPattern;
pub use pattern::FilterPatternKind;
pub use pattern::FilterPatternPolarity;
pub use pattern::LiteralCharacter;
pub use pattern::PatternElement;
pub use pattern::RepeatedAtom;
pub use pattern::Repetition;
pub use problem::FilterPatternProblem;
pub use problem::FilterPatternProblemKind;
pub use problem::FilterPatternProblems;
pub use problem::GitReferenceNameViolation;
pub use runner_label_pattern::RunnerLabelPattern;
pub use runner_label_pattern::RunnerLabelPatternProblem;
pub use runner_label_pattern::parse_runner_label_pattern;

pub fn parse_filter_pattern(
    text: &str,
    kind: FilterPatternKind,
) -> Result<FilterPattern, FilterPatternProblems> {
    parser::parse_filter_pattern(text, kind)
}
