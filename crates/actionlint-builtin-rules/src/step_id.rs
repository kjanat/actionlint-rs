use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
    ScopeOwner, Step,
};
use actionlint_semantic_facts::steps_of_sequence_owner;
use actionlint_workflow_model::Step as StepDeclaration;

use crate::github_probe_runs;
use crate::identifier_validation::{
    IdentifierDefect, describe_identifier_defect, identifier_defect,
};
use crate::pinned_sources;

pub struct StepId;

pub const INVALID_STEP_ID: RuleCode = RuleCode {
    name: "invalid-step-id",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line("src/Sdk/WorkflowParser/Conversion/IdBuilder.cs", 136),
    ),
};

pub const RESERVED_STEP_ID_PREFIX: RuleCode = RuleCode {
    name: "reserved-step-id-prefix",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line("src/Sdk/WorkflowParser/Conversion/IdBuilder.cs", 141),
    ),
};

pub const DUPLICATE_STEP_ID: RuleCode = RuleCode {
    name: "duplicate-step-id",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::DUPLICATE_STEP_ID_IGNORING_CASE_PROBE],
        },
    ),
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
        code_families: &[],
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
                DiagnosticWording::stating(format!(
                    "step id \"{}\" repeats the id \"{}\" of an earlier step",
                    id.value, earlier_id.value
                ))
                .with_help("step ids in one sequence compare without case"),
            );
        }
    }
}
