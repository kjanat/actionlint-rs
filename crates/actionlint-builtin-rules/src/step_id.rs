use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::subjects::Step;
use actionlint_workflow_documents::model::Step as StepDeclaration;

use crate::identifier_validation::IdentifierDefect;
use crate::identifier_validation::describe_identifier_defect;
use crate::identifier_validation::identifier_defect;

pub struct StepId;

pub const INVALID_STEP_ID: RuleCode = RuleCode::new("invalid-step-id", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const RESERVED_STEP_ID_PREFIX: RuleCode =
    RuleCode::new("reserved-step-id-prefix", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const DUPLICATE_STEP_ID: RuleCode = RuleCode::new("duplicate-step-id", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

impl Rule for StepId {
    type Subject = Step;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "step-id",
        "Validate step ids and require each id once per step sequence, compared without case",
        &[
            &INVALID_STEP_ID,
            &RESERVED_STEP_ID_PREFIX,
            &DUPLICATE_STEP_ID,
        ],
    );

    fn check<'project>(
        &self,
        subject: &&'project StepDeclaration,
        context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let Some(id) = &subject.id else {
            return;
        };
        // `ConvertToStep` skips an empty id.
        //
        // - [`WorkflowTemplateConverter.cs`, line 1681][empty-id]
        //
        // [empty-id]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L1681
        if id.value.is_empty() {
            return;
        }
        if let Some(defect) = identifier_defect(&id.value) {
            let code = match defect {
                IdentifierDefect::ReservedPrefix => &RESERVED_STEP_ID_PREFIX,
                IdentifierDefect::Empty
                | IdentifierDefect::InvalidFirstCharacter { .. }
                | IdentifierDefect::InvalidCharacter { .. }
                | IdentifierDefect::TooLong { .. } => &INVALID_STEP_ID,
            };
            report.report(
                code,
                id.span,
                describe_identifier_defect("step", &id.value, defect),
            );
            return;
        }
        let scope = context.scope();
        let ScopeOwner::Steps(owner) = scope.owner else {
            return;
        };
        let earlier_id = scope
            .document
            .steps_of_sequence_with_id(owner, &id.value)
            .filter(|step| step.span.start() < subject.span.start())
            .filter_map(|step| step.id.as_ref())
            .find(|earlier_id| identifier_defect(&earlier_id.value).is_none());
        if let Some(earlier_id) = earlier_id {
            report.report(
                &DUPLICATE_STEP_ID,
                id.span,
                if id.value == earlier_id.value {
                    format!("step id \"{}\" is already used by an earlier step", id.value)
                } else {
                    format!(
                        "step id \"{}\" is the same as \"{}\" of an earlier step, case doesn't count",
                        id.value, earlier_id.value
                    )
                },
            );
        }
    }
}
