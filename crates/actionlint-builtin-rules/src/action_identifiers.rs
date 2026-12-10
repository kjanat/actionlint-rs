use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    ActionInputDeclaration, ActionOutputDeclaration, GithubRunEffect, Reporter, Rule, RuleCode,
    RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{ActionInput, ActionOutput, Spanned};

use crate::identifier_validation::{
    IdentifierDefect, describe_identifier_defect, identifier_defect,
};

pub struct ActionInputId;

pub struct ActionOutputId;

pub const INVALID_ACTION_INPUT_ID: RuleCode = RuleCode {
    name: "invalid-action-input-id",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const INVALID_ACTION_OUTPUT_ID: RuleCode = RuleCode {
    name: "invalid-action-output-id",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "action-input-id",
        description: "Report action input ids with characters other than ASCII letters, digits, \"_\" and \"-\"",
        codes: &[&INVALID_ACTION_INPUT_ID],
        code_families: &[],
    };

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "action-output-id",
        description: "Report action output ids with characters other than ASCII letters, digits, \"_\" and \"-\"",
        codes: &[&INVALID_ACTION_OUTPUT_ID],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project ActionOutput,
        _context: &RuleContext<'project, ActionOutputDeclaration>,
        report: &mut Reporter,
    ) {
        report_invalid_characters("output", &subject.id, &INVALID_ACTION_OUTPUT_ID, report);
    }
}
