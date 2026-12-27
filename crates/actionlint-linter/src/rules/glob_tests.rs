use actionlint_workflow::glob::FilterPatternProblemKind;
use actionlint_workflow::glob::GitReferenceNameViolation;
use actionlint_workflow::model::TriggerFilterKind;

use crate::rules::glob::filter_name;
use crate::rules::glob::filter_problem_description;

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
            "has the line break U+2028 in it".to_owned(),
        ),
        (
            FilterPatternProblemKind::EmptyCharacterClass,
            "has empty [ ]".to_owned(),
        ),
        (
            FilterPatternProblemKind::UnterminatedCharacterClass,
            "has a \"[\" without \"]\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::InvalidCharacterClassMember {
                character: '\u{200B}',
            },
            "has U+200B between [ and ]".to_owned(),
        ),
        (
            FilterPatternProblemKind::MissingRangeEnd,
            "has a range without an end".to_owned(),
        ),
        (
            FilterPatternProblemKind::RangeEndsOfDifferentKinds {
                first: 'a',
                last: '9',
            },
            "mixes two kinds of characters in the range \"a\"-\"9\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::ReversedRange {
                first: 'z',
                last: 'a',
            },
            "has the range \"z\"-\"a\" the wrong way around".to_owned(),
        ),
        (
            FilterPatternProblemKind::SingleCharacterClass,
            "has only one character between [ and ]".to_owned(),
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
            "has two \"/\" in a row".to_owned(),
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
            "and branch and tag names can't have a backslash",
        ),
        (
            GitReferenceNameViolation::ForbiddenCharacter,
            "which branch and tag names can't have",
        ),
        (
            GitReferenceNameViolation::EscapedBackslash,
            "and branch and tag names can't have an escaped backslash",
        ),
        (
            GitReferenceNameViolation::ControlCharacter,
            "and branch and tag names can't have control characters",
        ),
        (
            GitReferenceNameViolation::ConsecutiveDots,
            "and branch and tag names can't have \"..\"",
        ),
        (
            GitReferenceNameViolation::AtBrace,
            "and branch and tag names can't have \"@{\"",
        ),
        (
            GitReferenceNameViolation::LeadingSlash,
            "and branch and tag names can't start with \"/\"",
        ),
        (
            GitReferenceNameViolation::ConsecutiveSlashes,
            "and branch and tag names can't have two \"/\" in a row",
        ),
        (
            GitReferenceNameViolation::TrailingSlashOrDot,
            "and branch and tag names can't end with \"/\" or \".\"",
        ),
        (
            GitReferenceNameViolation::ComponentStartsWithDot,
            "and branch and tag names can't have a part that starts with \".\"",
        ),
        (
            GitReferenceNameViolation::ComponentEndsWithLock,
            "and branch and tag names can't have a part that ends with \".lock\"",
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
            expected: format!("tags pattern has U+0007, {description}")
        );
    }
}
