use crate::pattern::{FilterPattern, PatternElement, Repetition};

fn advance_over_single_character(
    reachable: &[bool],
    characters: &[char],
    repetition: Repetition,
    accepts: impl Fn(char) -> bool,
) -> Vec<bool> {
    let mut next = match repetition {
        Repetition::ZeroOrOnce => reachable.to_vec(),
        Repetition::ExactlyOnce | Repetition::OneOrMore => vec![false; reachable.len()],
    };
    for (index, character) in characters.iter().enumerate() {
        if !accepts(*character) {
            continue;
        }
        let can_start_here = reachable[index];
        let continues_run = repetition == Repetition::OneOrMore && next[index];
        if can_start_here || continues_run {
            next[index + 1] = true;
        }
    }
    next
}

fn advance_over_run(
    reachable: &[bool],
    characters: &[char],
    continues_run: impl Fn(char) -> bool,
) -> Vec<bool> {
    let mut next = reachable.to_vec();
    for (index, character) in characters.iter().enumerate() {
        if next[index] && continues_run(*character) {
            next[index + 1] = true;
        }
    }
    next
}

fn advance_over_leading_directories(reachable: &[bool], characters: &[char]) -> Vec<bool> {
    let mut next = reachable.to_vec();
    let mut any_earlier_position_reachable = false;
    for (index, character) in characters.iter().enumerate() {
        any_earlier_position_reachable |= reachable[index];
        if any_earlier_position_reachable && *character == '/' {
            next[index + 1] = true;
        }
    }
    next
}

impl PatternElement {
    fn advance(&self, reachable: &[bool], characters: &[char]) -> Vec<bool> {
        match self {
            Self::Literal(literal) => advance_over_single_character(
                reachable,
                characters,
                literal.repetition,
                |character| character == literal.atom.character,
            ),
            Self::Class(class) => advance_over_single_character(
                reachable,
                characters,
                class.repetition,
                |character| class.atom.contains(character),
            ),
            Self::SingleSegmentWildcard => {
                advance_over_run(reachable, characters, |character| character != '/')
            }
            Self::AnyCharacterWildcard => advance_over_run(reachable, characters, |_| true),
            Self::LeadingDirectoriesWildcard => {
                advance_over_leading_directories(reachable, characters)
            }
        }
    }
}

impl FilterPattern {
    pub fn matches(&self, text: &str) -> bool {
        let characters: Vec<char> = text.chars().collect();
        let mut reachable = vec![false; characters.len() + 1];
        reachable[0] = true;
        for element in self.elements() {
            reachable = element.advance(&reachable, &characters);
        }
        reachable[characters.len()]
    }
}
