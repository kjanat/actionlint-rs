use crate::glob::matcher::elements_match_text;
use crate::glob::pattern::CharacterClass;
use crate::glob::pattern::CharacterRange;
use crate::glob::pattern::LiteralCharacter;
use crate::glob::pattern::PatternElement;
use crate::glob::pattern::RepeatedAtom;
use crate::glob::pattern::Repetition;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerLabelPattern {
    text: String,
    elements: Vec<PatternElement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerLabelPatternProblem {
    TrailingBackslash,
    UnterminatedCharacterClass,
    EmptyCharacterClass,
    MalformedCharacterRange,
}

const SEPARATOR: CharacterRange = CharacterRange {
    first: '/',
    last: '/',
};

/// The syntax follows Go's `path.Match`, which actionlint applies to `repository.runners`.
///
/// - [`labels.go`, line 221][path-match]
///
/// [path-match]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/runners/labels.go#L221
pub fn parse_runner_label_pattern(
    text: &str,
) -> Result<RunnerLabelPattern, RunnerLabelPatternProblem> {
    let mut elements = Vec::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        let element = match character {
            '*' => PatternElement::SingleSegmentWildcard,
            '?' => class_element(CharacterClass {
                negated: true,
                members: vec![SEPARATOR],
            }),
            '\\' => {
                let character = characters
                    .next()
                    .ok_or(RunnerLabelPatternProblem::TrailingBackslash)?;
                literal_element(character, true)
            }
            '[' => class_element(character_class(&mut characters)?),
            other => literal_element(other, false),
        };
        elements.push(element);
    }
    Ok(RunnerLabelPattern {
        text: text.to_owned(),
        elements,
    })
}

fn literal_element(character: char, escaped: bool) -> PatternElement {
    PatternElement::Literal(RepeatedAtom {
        atom: LiteralCharacter { character, escaped },
        repetition: Repetition::ExactlyOnce,
    })
}

fn class_element(class: CharacterClass) -> PatternElement {
    PatternElement::Class(RepeatedAtom {
        atom: class,
        repetition: Repetition::ExactlyOnce,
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
) -> Result<CharacterClass, RunnerLabelPatternProblem> {
    let negated = characters.as_str().starts_with('^');
    if negated {
        characters.next();
    }
    let mut members = Vec::new();
    loop {
        if characters.as_str().starts_with(']') {
            characters.next();
            if members.is_empty() {
                return Err(RunnerLabelPatternProblem::EmptyCharacterClass);
            }
            if negated {
                members.push(SEPARATOR);
            }
            return Ok(CharacterClass { negated, members });
        }
        let first = class_character(characters)?;
        let last = if characters.as_str().starts_with('-') {
            characters.next();
            class_character(characters)?
        } else {
            first
        };
        members.push(CharacterRange { first, last });
    }
}

impl RunnerLabelPattern {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn matches(&self, label: &str) -> bool {
        elements_match_text(&self.elements, label)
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
        let cases = [
            ("linux.2xlarge", "linux.2xlarge", true),
            ("linux.2xlarge", "Linux.2xlarge", false),
            ("linux-*", "linux-arm64", true),
            ("linux-*", "linux-", true),
            ("linux-*", "linux-a/b", false),
            ("gpu-?", "gpu-1", true),
            ("gpu-?", "gpu-12", false),
            ("a?b", "a/b", false),
            ("node-[0-9]", "node-7", true),
            ("node-[0-9]", "node-x", false),
            ("node-[^0-9]", "node-x", true),
            ("node-[^0-9]", "node-7", false),
            ("x[^0-9]", "x/", false),
            ("a[xy]c", "ayc", true),
            ("a[/]c", "a/c", true),
            ("[z-a]", "m", false),
            ("*", "", true),
            ("?", "", false),
            ("", "", true),
            ("", "a", false),
            ("\\*", "*", true),
            ("\\*", "a", false),
            ("[\\]]", "]", true),
            ("*-*-large", "macos-26-large", true),
        ];
        let actual: Vec<(&str, &str, bool)> = cases
            .iter()
            .map(|(pattern, label, _)| (*pattern, *label, matches(pattern, label)))
            .collect();
        similar_asserts::assert_eq!(actual: actual, expected: cases.to_vec());
        similar_asserts::assert_eq!(
            actual: parse_runner_label_pattern("linux-*").map(|pattern| pattern.text().to_owned()),
            expected: Ok("linux-*".to_owned())
        );
    }

    #[test]
    fn a_pattern_with_many_wildcards_matches_a_long_label_without_trying_every_length() {
        let pattern = "*a".repeat(200);
        let label = "a".repeat(2_000);
        assert!(matches(&pattern, &label));
        assert!(!matches(&format!("{pattern}*b"), &label));
    }

    #[test]
    fn malformed_patterns_give_typed_problems() {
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
            similar_asserts::assert_eq!(
                actual: parse_runner_label_pattern(pattern),
                expected: Err(problem),
                "{pattern}"
            );
        }
    }
}
