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

pub const INVALID_JOB_ID: RuleCode = RuleCode {
    name: "invalid-job-id",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::JOB_ID_OF_100_CHARACTERS_PROBE],
        },
    ),
};

pub const RESERVED_JOB_ID_PREFIX: RuleCode = RuleCode {
    name: "reserved-job-id-prefix",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::JOB_ID_WITH_DOUBLE_UNDERSCORE_PREFIX_PROBE],
        },
    ),
};

impl Rule for JobId {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "job-id",
        description: "Validate job ids against the characters, length and prefix GitHub Actions accepts",
        codes: &[&INVALID_JOB_ID, &RESERVED_JOB_ID_PREFIX],
        code_families: &[],
    };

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
