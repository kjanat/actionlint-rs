use actionlint_diagnostic::Severity;
use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
use actionlint_project_model::ActionContract;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, StepWith,
    StepWithView,
};
use actionlint_workflow_model::{Templated, TemplatedMappingEntry};

pub struct DeprecatedInput;

pub const DEPRECATED_INPUT_SUPPLIED: RuleCode = RuleCode {
    name: "deprecated-input-supplied",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for DeprecatedInput {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "deprecated-input",
        description: "Report step inputs that the called action marks as deprecated",
        codes: &[&DEPRECATED_INPUT_SUPPLIED],
    };

    // The runner warns about each supplied input that has a deprecationMessage at upstream/actions-runner src/Runner.Worker/ActionRunner.cs:190.
    fn check<'project>(
        &self,
        subject: &StepWithView<'project>,
        context: &RuleContext<'project, StepWith>,
        report: &mut Reporter,
    ) {
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let ActionContract::Declared { manifest } = context.project().action_contract(action)
        else {
            return;
        };
        let Templated::Literal(inputs) = subject.inputs else {
            return;
        };
        let declarations = manifest
            .inputs
            .iter()
            .flat_map(|inputs| &inputs.declarations);
        for entry in &inputs.value.entries {
            let TemplatedMappingEntry::Named { name, .. } = entry else {
                continue;
            };
            let Some(message) = declarations
                .clone()
                .find(|declaration| equals_ordinal_ignore_case(&declaration.id.value, &name.value))
                .and_then(|declaration| declaration.deprecation_message.as_ref())
            else {
                continue;
            };
            let reason = message
                .value
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let reason = reason.trim_end_matches(['.', ' ']);
            let suffix = if reason.is_empty() {
                String::new()
            } else {
                format!(": {reason}")
            };
            report.report(
                &DEPRECATED_INPUT_SUPPLIED,
                name.span,
                format!(
                    "action \"{}\" deprecates input \"{}\", and the runner warns when a step supplies it{suffix}",
                    subject.uses.text.value, name.value
                ),
            );
        }
    }
}
