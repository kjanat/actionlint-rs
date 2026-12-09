#[derive(Debug, Clone, PartialEq, Eq)]
enum PatternItem {
    Character(char),
    AnySequence,
    AnyCharacter,
    CharacterClass {
        negated: ClassNegation,
        ranges: Vec<(char, char)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClassNegation {
    MatchesListed,
    MatchesUnlisted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerLabelPattern {
    text: String,
    items: Vec<PatternItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerLabelPatternProblem {
    TrailingBackslash,
    UnterminatedCharacterClass,
    EmptyCharacterClass,
    MalformedCharacterRange,
}

const SEPARATOR: char = '/';

/// The syntax follows Go's `path.Match`, which actionlint applies to `repository.runners`.
///
/// - [`labels.go`, line 221][path-match]
///
/// [path-match]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/runners/labels.go#L221
pub fn parse_runner_label_pattern(
    text: &str,
) -> Result<RunnerLabelPattern, RunnerLabelPatternProblem> {
    let mut items = Vec::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        let item = match character {
            '*' => PatternItem::AnySequence,
            '?' => PatternItem::AnyCharacter,
            '\\' => PatternItem::Character(
                characters
                    .next()
                    .ok_or(RunnerLabelPatternProblem::TrailingBackslash)?,
            ),
            '[' => character_class(&mut characters)?,
            other => PatternItem::Character(other),
        };
        items.push(item);
    }
    Ok(RunnerLabelPattern {
        text: text.to_owned(),
        items,
    })
}

fn class_character(
    characters: &mut std::str::Chars<'_>,
) -> Result<char, RunnerLabelPatternProblem> {
    match characters.next() {
        None => Err(RunnerLabelPatternProblem::UnterminatedCharacterClass),
        Some('\\') => characters
            .next()
            .ok_or(RunnerLabelPatternProblem::UnterminatedCharacterClass),
        Some('-' | ']') => Err(RunnerLabelPatternProblem::MalformedCharacterRange),
        Some(character) => Ok(character),
    }
}

fn character_class(
    characters: &mut std::str::Chars<'_>,
) -> Result<PatternItem, RunnerLabelPatternProblem> {
    let negated = if characters.as_str().starts_with('^') {
        characters.next();
        ClassNegation::MatchesUnlisted
    } else {
        ClassNegation::MatchesListed
    };
    let mut ranges = Vec::new();
    loop {
        if characters.as_str().starts_with(']') {
            characters.next();
            if ranges.is_empty() {
                return Err(RunnerLabelPatternProblem::EmptyCharacterClass);
            }
            return Ok(PatternItem::CharacterClass { negated, ranges });
        }
        let low = class_character(characters)?;
        let high = if characters.as_str().starts_with('-') {
            characters.next();
            class_character(characters)?
        } else {
            low
        };
        ranges.push((low, high));
    }
}

impl RunnerLabelPattern {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn matches(&self, label: &str) -> bool {
        let label: Vec<char> = label.chars().collect();
        matches_from(&self.items, &label)
    }
}

fn matches_from(items: &[PatternItem], label: &[char]) -> bool {
    let Some((item, rest)) = items.split_first() else {
        return label.is_empty();
    };
    match item {
        PatternItem::AnySequence => (0..=label.len())
            .take_while(|&taken| {
                label[..taken]
                    .iter()
                    .all(|&character| character != SEPARATOR)
            })
            .any(|taken| matches_from(rest, &label[taken..])),
        PatternItem::AnyCharacter => label
            .split_first()
            .is_some_and(|(&first, remaining)| first != SEPARATOR && matches_from(rest, remaining)),
        PatternItem::Character(expected) => label
            .split_first()
            .is_some_and(|(first, remaining)| first == expected && matches_from(rest, remaining)),
        PatternItem::CharacterClass { negated, ranges } => {
            label.split_first().is_some_and(|(&first, remaining)| {
                let listed = ranges
                    .iter()
                    .any(|&(low, high)| low <= first && first <= high);
                let accepted = match negated {
                    ClassNegation::MatchesListed => listed,
                    ClassNegation::MatchesUnlisted => !listed && first != SEPARATOR,
                };
                accepted && matches_from(rest, remaining)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, label: &str) -> bool {
        parse_runner_label_pattern(pattern).is_ok_and(|pattern| pattern.matches(label))
    }

    #[test]
    fn patterns_follow_go_path_match() {
        assert!(matches("linux.2xlarge", "linux.2xlarge"));
        assert!(!matches("linux.2xlarge", "Linux.2xlarge"));
        assert!(matches("linux-*", "linux-arm64"));
        assert!(matches("linux-*", "linux-"));
        assert!(!matches("linux-*", "linux-a/b"));
        assert!(matches("gpu-?", "gpu-1"));
        assert!(!matches("gpu-?", "gpu-12"));
        assert!(!matches("a?b", "a/b"));
        assert!(matches("node-[0-9]", "node-7"));
        assert!(!matches("node-[0-9]", "node-x"));
        assert!(matches("node-[^0-9]", "node-x"));
        assert!(!matches("node-[^0-9]", "node-7"));
        assert!(!matches("x[^0-9]", "x/"));
        assert!(matches("a[xy]c", "ayc"));
        assert!(matches("\\*", "*"));
        assert!(!matches("\\*", "a"));
        assert!(matches("[\\]]", "]"));
        assert!(matches("*-*-large", "macos-26-large"));
        assert_eq!(
            parse_runner_label_pattern("linux-*").map(|pattern| pattern.text().to_owned()),
            Ok("linux-*".to_owned())
        );
    }

    #[test]
    fn malformed_patterns_are_typed_problems() {
        for (pattern, problem) in [
            ("a\\", RunnerLabelPatternProblem::TrailingBackslash),
            ("[a", RunnerLabelPatternProblem::UnterminatedCharacterClass),
            (
                "[a\\",
                RunnerLabelPatternProblem::UnterminatedCharacterClass,
            ),
            ("[]", RunnerLabelPatternProblem::EmptyCharacterClass),
            ("[^]", RunnerLabelPatternProblem::EmptyCharacterClass),
            ("[a-]", RunnerLabelPatternProblem::MalformedCharacterRange),
            ("[-a]", RunnerLabelPatternProblem::MalformedCharacterRange),
        ] {
            assert_eq!(
                parse_runner_label_pattern(pattern),
                Err(problem),
                "{pattern}"
            );
        }
    }
}
