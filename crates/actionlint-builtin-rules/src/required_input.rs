use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
use actionlint_project_model::ActionContract;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, UsesStep,
    UsesStepView,
};
use actionlint_workflow_model::{ActionInput, StepInputs, Templated, TemplatedMappingEntry};

pub struct RequiredInput;

pub const REQUIRED_INPUT_NOT_SUPPLIED: RuleCode = RuleCode {
    name: "required-input-not-supplied",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for RequiredInput {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "required-input",
        description: "Report required action inputs without a default that a step does not supply",
        codes: &[&REQUIRED_INPUT_NOT_SUPPLIED],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let ActionContract::Declared { manifest } = context.project().action_contract(action)
        else {
            return;
        };
        let Some(supplied) = supplied_input_names(subject.inputs) else {
            return;
        };
        let declarations = manifest
            .inputs
            .iter()
            .flat_map(|inputs| &inputs.declarations);
        for input in declarations.filter(|input| requires_a_value(input)) {
            let name = input.id.value.as_str();
            if supplied
                .iter()
                .any(|supplied| equals_ordinal_ignore_case(supplied, name))
            {
                continue;
            }
            report.report(
                &REQUIRED_INPUT_NOT_SUPPLIED,
                subject.uses.text.span,
                DiagnosticWording::stating(format!(
                    "action \"{}\" requires input \"{name}\", which has no default",
                    subject.uses.text.value
                ))
                .with_help("supply it under \"with\""),
            );
        }
    }
}

/// The language service counts an input as missing when it is required and declares no default.
///
/// - [`validate-action-reference.ts`, line 128][missing-required-input]
///
/// [missing-required-input]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/languageservice/src/validate-action-reference.ts#L128
fn requires_a_value(input: &ActionInput) -> bool {
    input
        .required
        .as_ref()
        .is_some_and(|required| required.value)
        && input.default.is_none()
}

fn supplied_input_names(inputs: Option<&Templated<StepInputs>>) -> Option<Vec<&str>> {
    let Some(inputs) = inputs else {
        return Some(Vec::new());
    };
    let Templated::Literal(inputs) = inputs else {
        return None;
    };
    inputs
        .value
        .entries
        .iter()
        .map(|entry| match entry {
            TemplatedMappingEntry::Named { name, .. } => Some(name.value.as_str()),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        })
        .collect()
}
