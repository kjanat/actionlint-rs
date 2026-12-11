use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, Job, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_workflow_model::Job as JobDeclaration;

use crate::github_probe_runs;
use crate::identifier_validation::{
    IdentifierDefect, describe_identifier_defect, identifier_defect,
};

pub struct JobId;

pub const INVALID_JOB_ID: RuleCode = RuleCode::new(
    "invalid-job-id",
    Severity::Error,
    GithubRunEffect::RunFailsAtLoadOrStartup(RunEffectEvidence::MeasuredOnGithub {
        measurements: &[github_probe_runs::JOB_ID_OF_100_CHARACTERS_PROBE],
    }),
);

pub const RESERVED_JOB_ID_PREFIX: RuleCode = RuleCode::new(
    "reserved-job-id-prefix",
    Severity::Error,
    GithubRunEffect::RunFailsAtLoadOrStartup(RunEffectEvidence::MeasuredOnGithub {
        measurements: &[github_probe_runs::JOB_ID_WITH_DOUBLE_UNDERSCORE_PREFIX_PROBE],
    }),
);

impl Rule for JobId {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "job-id",
        "Validate job ids against the characters, length and prefix GitHub Actions accepts",
        &[&INVALID_JOB_ID, &RESERVED_JOB_ID_PREFIX],
    );

    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        _context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let id = &subject.id;
        let Some(defect) = identifier_defect(&id.value) else {
            return;
        };
        let code = match defect {
            IdentifierDefect::ReservedPrefix => &RESERVED_JOB_ID_PREFIX,
            IdentifierDefect::Empty
            | IdentifierDefect::InvalidFirstCharacter { .. }
            | IdentifierDefect::InvalidCharacter { .. }
            | IdentifierDefect::TooLong { .. } => &INVALID_JOB_ID,
        };
        report.report(
            code,
            id.span,
            describe_identifier_defect("job", &id.value, defect),
        );
    }
}
