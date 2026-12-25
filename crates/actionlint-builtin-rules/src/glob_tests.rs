use actionlint_glob_matching::{FilterPatternProblemKind, GitReferenceNameViolation};
use actionlint_workflow_documents::model::TriggerFilterKind;

use crate::glob::{filter_name, filter_problem_description};

fn message(filter: TriggerFilterKind, problem: FilterPatternProblemKind) -> String {
    format!(
        "{} pattern {}",
        filter_name(filter),
        filter_problem_description(problem)
    )
}

#[test]
fn filter_pattern_problems_name_characters_by_code_point() {
    let filters = [
        (TriggerFilterKind::Branches, "branches"),
        (TriggerFilterKind::BranchesIgnore, "branches-ignore"),
        (TriggerFilterKind::Tags, "tags"),
        (TriggerFilterKind::TagsIgnore, "tags-ignore"),
        (TriggerFilterKind::Paths, "paths"),
        (TriggerFilterKind::PathsIgnore, "paths-ignore"),
        (TriggerFilterKind::Names, "names"),
        (TriggerFilterKind::Versions, "versions"),
        (TriggerFilterKind::Workflows, "workflows"),
    ];
    for (filter, name) in filters {
        similar_asserts::assert_eq!(
            actual: message(filter, FilterPatternProblemKind::EmptyPattern),
            expected: format!("{name} pattern is empty")
        );
    }
    let problems = [
        (
            FilterPatternProblemKind::NothingAfterNegation,
            "has nothing after \"!\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter,
            "has \"?\" without a character before it".to_owned(),
        ),
        (
            FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter,
            "has \"+\" without a character before it".to_owned(),
        ),
        (
            FilterPatternProblemKind::PatternOfOnlyPlusMatchesNothing,
            "is only \"+\" and matches nothing".to_owned(),
        ),
        (
            FilterPatternProblemKind::LineBreakInPattern {
                character: '\u{2028}',
            },
            "contains the line break U+2028".to_owned(),
        ),
        (
            FilterPatternProblemKind::EmptyCharacterClass,
            "has an empty character class".to_owned(),
        ),
        (
            FilterPatternProblemKind::UnterminatedCharacterClass,
            "has a character class without \"]\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::InvalidCharacterClassMember {
                character: '\u{200B}',
            },
            "has U+200B in a character class".to_owned(),
        ),
        (
            FilterPatternProblemKind::MissingRangeEnd,
            "has a character range without an end".to_owned(),
        ),
        (
            FilterPatternProblemKind::RangeEndsOfDifferentKinds {
                first: 'a',
                last: '9',
            },
            "has the range U+0061-U+0039 between characters of different kinds".to_owned(),
        ),
        (
            FilterPatternProblemKind::ReversedRange {
                first: 'z',
                last: 'a',
            },
            "has the range U+007A-U+0061 with its start after its end".to_owned(),
        ),
        (
            FilterPatternProblemKind::SingleCharacterClass,
            "has a character class with one character".to_owned(),
        ),
        (
            FilterPatternProblemKind::LeadingOrTrailingSpace,
            "starts or ends with a space".to_owned(),
        ),
        (
            FilterPatternProblemKind::DotSegment,
            "has a \".\" or \"..\" path segment".to_owned(),
        ),
        (
            FilterPatternProblemKind::LeadingSlash,
            "starts with \"/\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::ConsecutiveSlashes,
            "has consecutive \"/\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::TrailingSlash,
            "ends with \"/\"".to_owned(),
        ),
    ];
    for (problem, description) in problems {
        similar_asserts::assert_eq!(
            actual: message(TriggerFilterKind::Paths, problem),
            expected: format!("paths pattern {description}")
        );
    }
    let violations = [
        (
            GitReferenceNameViolation::UnescapableBackslash,
            "cannot contain a backslash",
        ),
        (
            GitReferenceNameViolation::ForbiddenCharacter,
            "cannot contain this character",
        ),
        (
            GitReferenceNameViolation::EscapedBackslash,
            "cannot contain an escaped backslash",
        ),
        (
            GitReferenceNameViolation::ControlCharacter,
            "cannot contain control characters",
        ),
        (
            GitReferenceNameViolation::ConsecutiveDots,
            "cannot contain \"..\"",
        ),
        (GitReferenceNameViolation::AtBrace, "cannot contain \"@{\""),
        (
            GitReferenceNameViolation::LeadingSlash,
            "cannot start with \"/\"",
        ),
        (
            GitReferenceNameViolation::ConsecutiveSlashes,
            "cannot contain consecutive \"/\"",
        ),
        (
            GitReferenceNameViolation::TrailingSlashOrDot,
            "cannot end with \"/\" or \".\"",
        ),
        (
            GitReferenceNameViolation::ComponentStartsWithDot,
            "cannot have a component that starts with \".\"",
        ),
        (
            GitReferenceNameViolation::ComponentEndsWithLock,
            "cannot have a component that ends with \".lock\"",
        ),
    ];
    for (violation, description) in violations {
        similar_asserts::assert_eq!(
            actual: message(
                TriggerFilterKind::Tags,
                FilterPatternProblemKind::InvalidGitReferenceNameCharacter {
                    character: '\u{7}',
                    violation,
                }
            ),
            expected: format!("tags pattern has U+0007, and Git reference names {description}")
        );
    }
}
