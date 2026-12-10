use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_glob_matching::{
    FilterPatternPolarity, FilterPatternProblemKind, GitReferenceNameViolation,
};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
    TriggerFilter, TriggerFilterView,
};
use actionlint_workflow_model::{ParsedFilterPattern, TriggerFilterKind};

use crate::github_probe_runs;
use crate::syntax_check::code_point;

pub struct Glob;

pub const INVALID_FILTER_PATTERN: RuleCode = RuleCode {
    name: "invalid-filter-pattern",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::FILTER_PATTERN_EMPTY_CHARACTER_CLASS_PROBE,
                github_probe_runs::FILTER_PATTERN_PLUS_AFTER_WILDCARD_PROBE,
                github_probe_runs::FILTER_PATTERN_QUESTION_MARK_AFTER_WILDCARD_PROBE,
                github_probe_runs::FILTER_PATTERN_RANGE_OF_LETTER_AND_DIGIT_PROBE,
                github_probe_runs::FILTER_PATTERN_RANGE_WITHOUT_END_PROBE,
                github_probe_runs::FILTER_PATTERN_REVERSED_RANGE_PROBE,
                github_probe_runs::FILTER_PATTERN_UNDERSCORE_IN_CHARACTER_CLASS_PROBE,
                github_probe_runs::FILTER_PATTERN_UNTERMINATED_CHARACTER_CLASS_PROBE,
            ],
        },
    ),
};

/// GitHub ran a workflow with each of these patterns in the runs that
/// tests/pipeline_against_github_probes.rs records for 2026-12-08-run-effect-evidence.
pub const FILTER_PATTERN_THAT_MATCHES_NOTHING: RuleCode = RuleCode {
    name: "filter-pattern-that-matches-nothing",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const NO_INCLUDING_FILTER_PATTERN: RuleCode = RuleCode {
    name: "no-including-filter-pattern",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for Glob {
    type Subject = TriggerFilter;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "glob",
        description: "Validate branch, tag, path and workflow name filter patterns, and require an including pattern in an inclusion filter",
        codes: &[
            &INVALID_FILTER_PATTERN,
            &FILTER_PATTERN_THAT_MATCHES_NOTHING,
            &NO_INCLUDING_FILTER_PATTERN,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &TriggerFilterView<'project>,
        _context: &RuleContext<'project, TriggerFilter>,
        report: &mut Reporter,
    ) {
        let filter = subject.filter;
        let mut every_pattern_excludes = !filter.patterns.is_empty();
        for pattern in &filter.patterns {
            match &pattern.pattern {
                ParsedFilterPattern::Parsed(parsed) => {
                    every_pattern_excludes &= parsed.polarity() == FilterPatternPolarity::Exclusion;
                }
                ParsedFilterPattern::Invalid { problems } => {
                    every_pattern_excludes = false;
                    for problem in problems {
                        let name = filter_name(filter.kind.value);
                        let description = filter_problem_description(problem.value);
                        match github_handling(problem.value, filter.kind.value) {
                            GithubPatternHandling::RejectsTheWorkflow => report.report(
                                &INVALID_FILTER_PATTERN,
                                problem.span,
                                format!("{name} pattern {description}"),
                            ),
                            GithubPatternHandling::MatchesNothing => report.report(
                                &FILTER_PATTERN_THAT_MATCHES_NOTHING,
                                problem.span,
                                format!(
                                    "{name} pattern {}, so it matches no {}",
                                    description_of_a_pattern_that_matches_nothing(problem.value),
                                    filtered_item(filter.kind.value)
                                ),
                            ),
                            GithubPatternHandling::MatchesAsWritten => {}
                        }
                    }
                }
                ParsedFilterPattern::NotParsed => every_pattern_excludes = false,
            }
        }
        let inclusion_filter = match filter.kind.value {
            TriggerFilterKind::Branches
            | TriggerFilterKind::Tags
            | TriggerFilterKind::Paths
            | TriggerFilterKind::Workflows => true,
            TriggerFilterKind::BranchesIgnore
            | TriggerFilterKind::TagsIgnore
            | TriggerFilterKind::PathsIgnore
            | TriggerFilterKind::Names
            | TriggerFilterKind::Versions => false,
        };
        // A filter with only "!" patterns selects nothing:
        // https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#onpushbranchestagsbranches-ignoretags-ignore
        if inclusion_filter && every_pattern_excludes {
            let name = filter_name(filter.kind.value);
            report.report(
                &NO_INCLUDING_FILTER_PATTERN,
                filter.kind.span,
                DiagnosticWording::stating(format!(
                    "every {name} pattern starts with \"!\", so {name} selects nothing"
                ))
                .with_help("add a pattern without \"!\""),
            );
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GithubPatternHandling {
    RejectsTheWorkflow,
    MatchesNothing,
    MatchesAsWritten,
}

fn filters_git_references(filter: TriggerFilterKind) -> bool {
    match filter {
        TriggerFilterKind::Branches
        | TriggerFilterKind::BranchesIgnore
        | TriggerFilterKind::Tags
        | TriggerFilterKind::TagsIgnore => true,
        TriggerFilterKind::Paths
        | TriggerFilterKind::PathsIgnore
        | TriggerFilterKind::Names
        | TriggerFilterKind::Versions
        | TriggerFilterKind::Workflows => false,
    }
}

fn github_handling(
    problem: FilterPatternProblemKind,
    filter: TriggerFilterKind,
) -> GithubPatternHandling {
    match problem {
        FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter
        | FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter
        | FilterPatternProblemKind::EmptyCharacterClass
        | FilterPatternProblemKind::UnterminatedCharacterClass
        | FilterPatternProblemKind::InvalidCharacterClassMember { .. }
        | FilterPatternProblemKind::MissingRangeEnd
        | FilterPatternProblemKind::RangeEndsOfDifferentKinds { .. }
        | FilterPatternProblemKind::ReversedRange { .. } => {
            GithubPatternHandling::RejectsTheWorkflow
        }
        FilterPatternProblemKind::EmptyPattern
        | FilterPatternProblemKind::NothingAfterNegation
        | FilterPatternProblemKind::PatternOfOnlyPlusMatchesNothing
        | FilterPatternProblemKind::InvalidGitReferenceNameCharacter { .. }
        | FilterPatternProblemKind::DotSegment
        | FilterPatternProblemKind::LeadingSlash
        | FilterPatternProblemKind::ConsecutiveSlashes
        | FilterPatternProblemKind::TrailingSlash => GithubPatternHandling::MatchesNothing,
        FilterPatternProblemKind::LineBreakInPattern { .. } if filters_git_references(filter) => {
            GithubPatternHandling::MatchesNothing
        }
        FilterPatternProblemKind::LineBreakInPattern { .. }
        | FilterPatternProblemKind::SingleCharacterClass
        | FilterPatternProblemKind::LeadingOrTrailingSpace => {
            GithubPatternHandling::MatchesAsWritten
        }
    }
}

fn description_of_a_pattern_that_matches_nothing(problem: FilterPatternProblemKind) -> String {
    match problem {
        FilterPatternProblemKind::PatternOfOnlyPlusMatchesNothing => "is only \"+\"".to_owned(),
        FilterPatternProblemKind::EmptyPattern
        | FilterPatternProblemKind::NothingAfterNegation
        | FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter
        | FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter
        | FilterPatternProblemKind::LineBreakInPattern { .. }
        | FilterPatternProblemKind::EmptyCharacterClass
        | FilterPatternProblemKind::UnterminatedCharacterClass
        | FilterPatternProblemKind::InvalidCharacterClassMember { .. }
        | FilterPatternProblemKind::MissingRangeEnd
        | FilterPatternProblemKind::RangeEndsOfDifferentKinds { .. }
        | FilterPatternProblemKind::ReversedRange { .. }
        | FilterPatternProblemKind::SingleCharacterClass
        | FilterPatternProblemKind::InvalidGitReferenceNameCharacter { .. }
        | FilterPatternProblemKind::LeadingOrTrailingSpace
        | FilterPatternProblemKind::DotSegment
        | FilterPatternProblemKind::LeadingSlash
        | FilterPatternProblemKind::ConsecutiveSlashes
        | FilterPatternProblemKind::TrailingSlash => filter_problem_description(problem),
    }
}

fn filtered_item(filter: TriggerFilterKind) -> &'static str {
    match filter {
        TriggerFilterKind::Branches | TriggerFilterKind::BranchesIgnore => "branch",
        TriggerFilterKind::Tags | TriggerFilterKind::TagsIgnore => "tag",
        TriggerFilterKind::Paths | TriggerFilterKind::PathsIgnore => "changed file path",
        TriggerFilterKind::Workflows => "workflow name",
        TriggerFilterKind::Names => "name",
        TriggerFilterKind::Versions => "version",
    }
}

pub(crate) fn filter_name(filter: TriggerFilterKind) -> &'static str {
    match filter {
        TriggerFilterKind::Branches => "branches",
        TriggerFilterKind::BranchesIgnore => "branches-ignore",
        TriggerFilterKind::Tags => "tags",
        TriggerFilterKind::TagsIgnore => "tags-ignore",
        TriggerFilterKind::Paths => "paths",
        TriggerFilterKind::PathsIgnore => "paths-ignore",
        TriggerFilterKind::Names => "names",
        TriggerFilterKind::Versions => "versions",
        TriggerFilterKind::Workflows => "workflows",
    }
}

pub(crate) fn filter_problem_description(problem: FilterPatternProblemKind) -> String {
    match problem {
        FilterPatternProblemKind::EmptyPattern => "is empty".to_owned(),
        FilterPatternProblemKind::NothingAfterNegation => "has nothing after \"!\"".to_owned(),
        FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter => {
            "has \"?\" without a character before it".to_owned()
        }
        FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter => {
            "has \"+\" without a character before it".to_owned()
        }
        FilterPatternProblemKind::PatternOfOnlyPlusMatchesNothing => {
            "is only \"+\" and matches nothing".to_owned()
        }
        FilterPatternProblemKind::LineBreakInPattern { character } => {
            format!("contains the line break {}", code_point(character))
        }
        FilterPatternProblemKind::EmptyCharacterClass => "has an empty character class".to_owned(),
        FilterPatternProblemKind::UnterminatedCharacterClass => {
            "has a character class without \"]\"".to_owned()
        }
        FilterPatternProblemKind::InvalidCharacterClassMember { character } => {
            format!("has {} in a character class", code_point(character))
        }
        FilterPatternProblemKind::MissingRangeEnd => {
            "has a character range without an end".to_owned()
        }
        FilterPatternProblemKind::RangeEndsOfDifferentKinds { first, last } => format!(
            "has the range {}-{} between characters of different kinds",
            code_point(first),
            code_point(last)
        ),
        FilterPatternProblemKind::ReversedRange { first, last } => format!(
            "has the range {}-{} with its start after its end",
            code_point(first),
            code_point(last)
        ),
        FilterPatternProblemKind::SingleCharacterClass => {
            "has a character class with one character".to_owned()
        }
        FilterPatternProblemKind::InvalidGitReferenceNameCharacter {
            character,
            violation,
        } => format!(
            "has {}, and Git reference names {}",
            code_point(character),
            git_reference_violation_description(violation)
        ),
        FilterPatternProblemKind::LeadingOrTrailingSpace => {
            "starts or ends with a space".to_owned()
        }
        FilterPatternProblemKind::DotSegment => "has a \".\" or \"..\" path segment".to_owned(),
        FilterPatternProblemKind::LeadingSlash => "starts with \"/\"".to_owned(),
        FilterPatternProblemKind::ConsecutiveSlashes => "has consecutive \"/\"".to_owned(),
        FilterPatternProblemKind::TrailingSlash => "ends with \"/\"".to_owned(),
    }
}

fn git_reference_violation_description(violation: GitReferenceNameViolation) -> &'static str {
    match violation {
        GitReferenceNameViolation::UnescapableBackslash => "cannot contain a backslash",
        GitReferenceNameViolation::ForbiddenCharacter => "cannot contain this character",
        GitReferenceNameViolation::EscapedBackslash => "cannot contain an escaped backslash",
        GitReferenceNameViolation::ControlCharacter => "cannot contain control characters",
        GitReferenceNameViolation::ConsecutiveDots => "cannot contain \"..\"",
        GitReferenceNameViolation::AtBrace => "cannot contain \"@{\"",
        GitReferenceNameViolation::LeadingSlash => "cannot start with \"/\"",
        GitReferenceNameViolation::ConsecutiveSlashes => "cannot contain consecutive \"/\"",
        GitReferenceNameViolation::TrailingSlashOrDot => "cannot end with \"/\" or \".\"",
        GitReferenceNameViolation::ComponentStartsWithDot => {
            "cannot have a component that starts with \".\""
        }
        GitReferenceNameViolation::ComponentEndsWithLock => {
            "cannot have a component that ends with \".lock\""
        }
    }
}
