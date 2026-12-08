use actionlint_diagnostic::Severity;
use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, ScopeOwner, Step,
};
use actionlint_semantic_facts::steps_of_sequence_owner;
use actionlint_workflow_model::Step as StepDeclaration;

use crate::identifier_validation::{
    IdentifierDefect, describe_identifier_defect, identifier_defect,
};

pub struct StepId;

pub const INVALID_STEP_ID: RuleCode = RuleCode {
    name: "invalid-step-id",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

pub const RESERVED_STEP_ID_PREFIX: RuleCode = RuleCode {
    name: "reserved-step-id-prefix",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

pub const DUPLICATE_STEP_ID: RuleCode = RuleCode {
    name: "duplicate-step-id",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

impl Rule for StepId {
    type Subject = Step;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "step-id",
        description: "Validate step ids and require each id once per step sequence, compared without case",
        codes: &[
            &INVALID_STEP_ID,
            &RESERVED_STEP_ID_PREFIX,
            &DUPLICATE_STEP_ID,
        ],
    };

    fn check<'project>(
        &self,
        subject: &&'project StepDeclaration,
        context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let Some(id) = &subject.id else {
            return;
        };
        // ConvertToStep skips an empty id at upstream/actions-runner src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs:1681.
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
        let ScopeOwner::Steps(owner) = context.scope().owner else {
            return;
        };
        let earlier = steps_of_sequence_owner(owner).into_iter().find(|step| {
            step.span.start() < subject.span.start()
                && step.id.as_ref().is_some_and(|earlier_id| {
                    identifier_defect(&earlier_id.value).is_none()
                        && equals_ordinal_ignore_case(&earlier_id.value, &id.value)
                })
        });
        if let Some(earlier_id) = earlier.and_then(|step| step.id.as_ref()) {
            report.report(
                &DUPLICATE_STEP_ID,
                id.span,
                format!(
                    "step id \"{}\" repeats the id \"{}\" of an earlier step; step ids in one sequence compare without case",
                    id.value, earlier_id.value
                ),
            );
        }
    }
}
