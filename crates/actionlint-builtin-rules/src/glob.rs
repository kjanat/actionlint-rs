use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_glob_matching::FilterPatternPolarity;
use actionlint_glob_matching::FilterPatternProblemKind;
use actionlint_glob_matching::GitReferenceNameViolation;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::TriggerFilter;
use actionlint_rule_analysis::subjects::TriggerFilterView;
use actionlint_workflow_documents::model::ParsedFilterPattern;
use actionlint_workflow_documents::model::TriggerFilterKind;

use crate::syntax_check::code_point;

pub struct Glob;

pub const INVALID_FILTER_PATTERN: RuleCode =
    RuleCode::new("invalid-filter-pattern", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// GitHub runs a workflow with each of these patterns. The probes are in
/// `probes/github/2026-12-08-run-effects`.
pub const FILTER_PATTERN_THAT_MATCHES_NOTHING: RuleCode =
    RuleCode::new("filter-pattern-that-matches-nothing", Severity::Warning);

pub const NO_INCLUDING_FILTER_PATTERN: RuleCode =
    RuleCode::new("no-including-filter-pattern", Severity::Error);

impl Rule for Glob {
    type Subject = TriggerFilter;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "glob",
        "Validate branch, tag, path and workflow name filter patterns, and require an including pattern in an inclusion filter",
        &[
            &INVALID_FILTER_PATTERN,
            &FILTER_PATTERN_THAT_MATCHES_NOTHING,
            &NO_INCLUDING_FILTER_PATTERN,
        ],
    );

    fn check<'project>(
        &self,
        subject: &TriggerFilterView<'project>,
        _context: &RuleContext<'project, TriggerFilter>,
        report: &mut Reporter,
    ) {
        let filter = subject.filter;
        let mut every_pattern_excludes = !filter.patterns.is_empty();
        for pattern in &filter.patterns {
            if pattern.text.value.is_empty() {
                every_pattern_excludes = false;
                continue;
            }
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
                                    "{name} pattern {}, so it never matches a {}",
                                    description_of_a_pattern_that_matches_nothing(problem.value),
                                    filtered_item(filter.kind.value)
                                ),
                            ),
                            GithubPatternHandling::MatchesAsWritten
                            | GithubPatternHandling::RejectedAsAnEmptyStringBySyntaxCheck => {}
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
                filter.patterns_span,
                DiagnosticWording::stating(format!(
                    "every {name} pattern starts with \"!\", so {name} never matches anything"
                )),
            );
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GithubPatternHandling {
    RejectsTheWorkflow,
    MatchesNothing,
    MatchesAsWritten,
    RejectedAsAnEmptyStringBySyntaxCheck,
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
    if problem.breaks_the_filter_pattern_syntax() {
        return GithubPatternHandling::RejectsTheWorkflow;
    }
    if problem == FilterPatternProblemKind::EmptyPattern {
        return GithubPatternHandling::RejectedAsAnEmptyStringBySyntaxCheck;
    }
    if matches!(
        problem,
        FilterPatternProblemKind::SingleCharacterClass
            | FilterPatternProblemKind::LeadingOrTrailingSpace
    ) {
        return GithubPatternHandling::MatchesAsWritten;
    }
    if matches!(problem, FilterPatternProblemKind::LineBreakInPattern { .. })
        && !filters_git_references(filter)
    {
        return GithubPatternHandling::MatchesAsWritten;
    }
    GithubPatternHandling::MatchesNothing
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
            format!("has the line break {} in it", code_point(character))
        }
        FilterPatternProblemKind::EmptyCharacterClass => "has empty [ ]".to_owned(),
        FilterPatternProblemKind::UnterminatedCharacterClass => {
            "has a \"[\" without \"]\"".to_owned()
        }
        FilterPatternProblemKind::InvalidCharacterClassMember { character } => {
            format!("has {} between [ and ]", code_point(character))
        }
        FilterPatternProblemKind::MissingRangeEnd => "has a range without an end".to_owned(),
        FilterPatternProblemKind::RangeEndsOfDifferentKinds { first, last } => format!(
            "mixes two kinds of characters in the range {}-{}",
            code_point(first),
            code_point(last)
        ),
        FilterPatternProblemKind::ReversedRange { first, last } => format!(
            "has the range {}-{} the wrong way around",
            code_point(first),
            code_point(last)
        ),
        FilterPatternProblemKind::SingleCharacterClass => {
            "has only one character between [ and ]".to_owned()
        }
        FilterPatternProblemKind::InvalidGitReferenceNameCharacter {
            character,
            violation: GitReferenceNameViolation::ForbiddenCharacter,
        } => format!(
            "has {}, which branch and tag names can't have",
            code_point(character)
        ),
        FilterPatternProblemKind::InvalidGitReferenceNameCharacter {
            character,
            violation,
        } => format!(
            "has {}, and branch and tag names {}",
            code_point(character),
            git_reference_violation_description(violation)
        ),
        FilterPatternProblemKind::LeadingOrTrailingSpace => {
            "starts or ends with a space".to_owned()
        }
        FilterPatternProblemKind::DotSegment => "has a \".\" or \"..\" path segment".to_owned(),
        FilterPatternProblemKind::LeadingSlash => "starts with \"/\"".to_owned(),
        FilterPatternProblemKind::ConsecutiveSlashes => "has two \"/\" in a row".to_owned(),
        FilterPatternProblemKind::TrailingSlash => "ends with \"/\"".to_owned(),
    }
}

fn git_reference_violation_description(violation: GitReferenceNameViolation) -> &'static str {
    match violation {
        GitReferenceNameViolation::UnescapableBackslash => "can't have a backslash",
        GitReferenceNameViolation::ForbiddenCharacter => "can't have that",
        GitReferenceNameViolation::EscapedBackslash => "can't have an escaped backslash",
        GitReferenceNameViolation::ControlCharacter => "can't have control characters",
        GitReferenceNameViolation::ConsecutiveDots => "can't have \"..\"",
        GitReferenceNameViolation::AtBrace => "can't have \"@{\"",
        GitReferenceNameViolation::LeadingSlash => "can't start with \"/\"",
        GitReferenceNameViolation::ConsecutiveSlashes => "can't have two \"/\" in a row",
        GitReferenceNameViolation::TrailingSlashOrDot => "can't end with \"/\" or \".\"",
        GitReferenceNameViolation::ComponentStartsWithDot => {
            "can't have a part that starts with \".\""
        }
        GitReferenceNameViolation::ComponentEndsWithLock => {
            "can't have a part that ends with \".lock\""
        }
    }
}
