use crate::interface::Reporter;
use crate::interface::Rule;
use crate::interface::RuleCode;
use crate::interface::RuleContext;
use crate::interface::RuleMetadata;
use crate::subjects::Job;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Severity;
use actionlint_workflow_documents::model::Job as JobDeclaration;

use crate::rules::identifiers::IdentifierDefect;
use crate::rules::identifiers::describe_identifier_defect;
use crate::rules::identifiers::identifier_defect;

pub struct JobId;

pub const INVALID_JOB_ID: RuleCode = RuleCode::new("invalid-job-id", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const RESERVED_JOB_ID_PREFIX: RuleCode =
    RuleCode::new("reserved-job-id-prefix", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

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
