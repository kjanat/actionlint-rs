use std::collections::HashSet;

use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_actions_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_rule_analysis::rule_interface::{
    Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::{UsesStep, UsesStepView};
use actionlint_workflow_documents::model::{
    ActionInput, StepInputs, Templated, TemplatedMappingEntry,
};

pub struct RequiredInput;

pub const REQUIRED_INPUT_NOT_SUPPLIED: RuleCode =
    RuleCode::new("required-input-not-supplied", Severity::Warning);

impl Rule for RequiredInput {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "required-input",
        "Report required action inputs without a default that a step does not supply",
        &[&REQUIRED_INPUT_NOT_SUPPLIED],
    );

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let Some(manifest) = context.project().manifest_of_action(action) else {
            return;
        };
        let Some(supplied) = keys_of_supplied_inputs(subject.inputs) else {
            return;
        };
        let declarations = manifest
            .inputs
            .iter()
            .flat_map(|inputs| &inputs.declarations);
        for input in declarations.filter(|input| requires_a_value(input)) {
            let name = input.id.value.as_str();
            if supplied.contains(&ordinal_ignore_case_key(name)) {
                continue;
            }
            report.report(
                &REQUIRED_INPUT_NOT_SUPPLIED,
                subject.uses.occurrence_span(),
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

fn keys_of_supplied_inputs(inputs: Option<&Templated<StepInputs>>) -> Option<HashSet<String>> {
    let Some(inputs) = inputs else {
        return Some(HashSet::new());
    };
    let Templated::Literal(inputs) = inputs else {
        return None;
    };
    inputs
        .value
        .entries
        .iter()
        .map(|entry| match entry {
            TemplatedMappingEntry::Named { name, .. } => Some(ordinal_ignore_case_key(&name.value)),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        })
        .collect()
}
