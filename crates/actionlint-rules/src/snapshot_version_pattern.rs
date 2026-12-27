use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Job;
use actionlint_workflow_documents::model::Job as JobDeclaration;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Snapshot;

use crate::glob::filter_problem_description;

pub struct SnapshotVersionPattern;

pub const INVALID_SNAPSHOT_VERSION_PATTERN: RuleCode =
    RuleCode::new("invalid-snapshot-version-pattern", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

impl Rule for SnapshotVersionPattern {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "snapshot-version-pattern",
        "Validate the filter pattern syntax of snapshot.version",
        &[&INVALID_SNAPSHOT_VERSION_PATTERN],
    );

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
            .filter(|problem| problem.value.breaks_the_filter_pattern_syntax())
        {
            report.report(
                &INVALID_SNAPSHOT_VERSION_PATTERN,
                problem.span,
                DiagnosticWording::stating(format!(
                    "snapshot.version {}",
                    filter_problem_description(problem.value)
                )),
            );
        }
    }
}
