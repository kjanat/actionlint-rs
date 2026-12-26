use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ActionInputDeclaration;
use actionlint_rule_analysis::subjects::ActionOutputDeclaration;
use actionlint_workflow_documents::model::ActionInput;
use actionlint_workflow_documents::model::ActionOutput;
use actionlint_workflow_documents::model::Spanned;

use crate::identifier_validation::IdentifierDefect;
use crate::identifier_validation::describe_identifier_defect;
use crate::identifier_validation::identifier_defect;

pub struct ActionInputId;

pub struct ActionOutputId;

pub const INVALID_ACTION_INPUT_ID: RuleCode =
    RuleCode::new("invalid-action-input-id", Severity::Warning);

pub const INVALID_ACTION_OUTPUT_ID: RuleCode =
    RuleCode::new("invalid-action-output-id", Severity::Warning);

/// The id pattern follows `checkActionIdentifiers` in the Go implementation, which checks
/// characters only.
///
/// - [`check.go`, line 425][check-action-identifiers]
///
/// [check-action-identifiers]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/actioncheck/check.go#L425
fn report_invalid_characters(
    kind: &str,
    id: &Spanned<String>,
    code: &'static RuleCode,
    report: &mut Reporter,
) {
    let Some(defect) = identifier_defect(&id.value) else {
        return;
    };
    match defect {
        IdentifierDefect::InvalidFirstCharacter { .. }
        | IdentifierDefect::InvalidCharacter { .. } => {
            report.report(
                code,
                id.span,
                describe_identifier_defect(kind, &id.value, defect),
            );
        }
        IdentifierDefect::Empty
        | IdentifierDefect::TooLong { .. }
        | IdentifierDefect::ReservedPrefix => {}
    }
}

impl Rule for ActionInputId {
    type Subject = ActionInputDeclaration;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "action-input-id",
        "Report action input ids with characters other than ASCII letters, digits, \"_\" and \"-\"",
        &[&INVALID_ACTION_INPUT_ID],
    );

    fn check<'project>(
        &self,
        subject: &&'project ActionInput,
        _context: &RuleContext<'project, ActionInputDeclaration>,
        report: &mut Reporter,
    ) {
        report_invalid_characters("input", &subject.id, &INVALID_ACTION_INPUT_ID, report);
    }
}

impl Rule for ActionOutputId {
    type Subject = ActionOutputDeclaration;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "action-output-id",
        "Report action output ids with characters other than ASCII letters, digits, \"_\" and \"-\"",
        &[&INVALID_ACTION_OUTPUT_ID],
    );

    fn check<'project>(
        &self,
        subject: &&'project ActionOutput,
        _context: &RuleContext<'project, ActionOutputDeclaration>,
        report: &mut Reporter,
    ) {
        report_invalid_characters("output", &subject.id, &INVALID_ACTION_OUTPUT_ID, report);
    }
}
