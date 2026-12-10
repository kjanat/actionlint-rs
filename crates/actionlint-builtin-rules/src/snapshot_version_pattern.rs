use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_glob_matching::FilterPatternProblemKind;
use actionlint_rule_api::{
    GithubRunEffect, Job, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_workflow_model::{Job as JobDeclaration, JobKind, Snapshot};

use crate::github_probe_runs;
use crate::glob::filter_problem_description;

pub struct SnapshotVersionPattern;

pub const INVALID_SNAPSHOT_VERSION_PATTERN: RuleCode = RuleCode {
    name: "invalid-snapshot-version-pattern",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::SNAPSHOT_VERSION_WITH_UNCLOSED_CHARACTER_CLASS_PROBE,
            ],
        },
    ),
};

impl Rule for SnapshotVersionPattern {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "snapshot-version-pattern",
        description: "Validate the filter pattern syntax of snapshot.version",
        codes: &[&INVALID_SNAPSHOT_VERSION_PATTERN],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        _context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let JobKind::StepRunning(job) = &subject.kind else {
            return;
        };
        let Some(Snapshot::Configured {
            version: Some(version),
            ..
        }) = &job.snapshot
        else {
            return;
        };
        let Err(problems) = &version.pattern else {
            return;
        };
        for problem in problems
            .iter()
            .filter(|problem| is_pattern_syntax_defect(problem.value))
        {
            report.report(
                &INVALID_SNAPSHOT_VERSION_PATTERN,
                problem.span,
                DiagnosticWording::stating(format!(
                    "snapshot.version {}, so GitHub rejects the workflow file",
                    filter_problem_description(problem.value)
                ))
                .with_help(
                    "write the version with the filter pattern syntax of branches, such as 2.* or 2.[0-9]",
                ),
            );
        }
    }
}

fn is_pattern_syntax_defect(problem: FilterPatternProblemKind) -> bool {
    match problem {
        FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter
        | FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter
        | FilterPatternProblemKind::EmptyCharacterClass
        | FilterPatternProblemKind::UnterminatedCharacterClass
        | FilterPatternProblemKind::InvalidCharacterClassMember { .. }
        | FilterPatternProblemKind::MissingRangeEnd
        | FilterPatternProblemKind::RangeEndsOfDifferentKinds { .. }
        | FilterPatternProblemKind::ReversedRange { .. } => true,
        FilterPatternProblemKind::EmptyPattern
        | FilterPatternProblemKind::NothingAfterNegation
        | FilterPatternProblemKind::PatternOfOnlyPlusMatchesNothing
        | FilterPatternProblemKind::LineBreakInPattern { .. }
        | FilterPatternProblemKind::SingleCharacterClass
        | FilterPatternProblemKind::InvalidGitReferenceNameCharacter { .. }
        | FilterPatternProblemKind::LeadingOrTrailingSpace
        | FilterPatternProblemKind::DotSegment
        | FilterPatternProblemKind::LeadingSlash
        | FilterPatternProblemKind::ConsecutiveSlashes
        | FilterPatternProblemKind::TrailingSlash => false,
    }
}
