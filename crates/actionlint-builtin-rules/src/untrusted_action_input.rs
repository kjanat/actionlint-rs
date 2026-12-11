use std::collections::BTreeSet;

use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_types::{TaintSource, tainted_values_in_rendered_text};
use actionlint_project_model::{
    ActionDeclaration, DocumentId, Project, ProjectDocument, UsesResolution, UsesSiteId,
};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, StepWith,
    StepWithView,
};
use actionlint_workflow_model::{StepExecution, Templated, TemplatedMappingEntry};

use crate::expression_rule_support::{quoted_list, source_span};
use crate::script_value_outcomes::{
    composite_steps, embedded_expressions, inputs_reaching, pasted_script_expressions,
};

pub struct UntrustedActionInput;

pub const UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT: RuleCode = RuleCode::new(
    "untrusted-value-pasted-into-action-script",
    Severity::Error,
    GithubRunEffect::NoEffectOnTheRun,
);

impl Rule for UntrustedActionInput {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "untrusted-action-input",
        "Report untrusted input that a step passes to an action input which the action pastes into script text",
        &[&UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT],
    );

    fn check<'project>(
        &self,
        subject: &StepWithView<'project>,
        context: &RuleContext<'project, StepWith>,
        report: &mut Reporter,
    ) {
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let ActionDeclaration::ManifestFile { manifest } = &action.declaration else {
            return;
        };
        let Templated::Literal(inputs) = subject.inputs else {
            return;
        };
        let pasted_inputs = pasted_inputs_of_action(context.project(), *manifest, &mut Vec::new());
        for entry in &inputs.value.entries {
            let TemplatedMappingEntry::Named { name, value } = entry else {
                continue;
            };
            if !pasted_inputs.contains(&name.value.to_ascii_lowercase()) {
                continue;
            }
            for expression in embedded_expressions(value) {
                for tainted in tainted_values_in_rendered_text(&expression.expression) {
                    let TaintSource::UntrustedEventInput { paths } = &tainted.source else {
                        continue;
                    };
                    report.report(
                        &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
                        source_span(expression, tainted.span),
                        DiagnosticWording::stating(format!(
                            "{} is untrusted input, and action \"{}\" pastes input \"{}\" into a script, where it can run as code",
                            quoted_list(paths.iter().map(String::as_str)),
                            subject.uses.text.value,
                            name.value
                        ))
                        .with_help(
                            "pass the value to a step through an environment variable, or let the action read the input from its environment",
                        ),
                    );
                }
            }
        }
    }
}

/// The inputs that an action pastes into a script, also through a `with` value of a nested
/// action that pastes that value.
fn pasted_inputs_of_action(
    project: &Project,
    manifest_document: DocumentId,
    actions_being_read: &mut Vec<DocumentId>,
) -> BTreeSet<String> {
    if actions_being_read.contains(&manifest_document) {
        return BTreeSet::new();
    }
    let Some(manifest) = project
        .document(manifest_document)
        .and_then(ProjectDocument::action_manifest)
    else {
        return BTreeSet::new();
    };
    actions_being_read.push(manifest_document);
    let steps = composite_steps(manifest);
    let mut pasted: BTreeSet<String> = steps
        .iter()
        .flat_map(|step| pasted_script_expressions(step))
        .flat_map(inputs_reaching)
        .collect();
    for step in &steps {
        let StepExecution::UsesAction(uses_step) = &step.execution else {
            continue;
        };
        let (Some(uses), Some(Templated::Literal(with))) = (&uses_step.uses, &uses_step.inputs)
        else {
            continue;
        };
        let Some(UsesResolution::Action(nested)) =
            project.uses_resolution(UsesSiteId::step(manifest_document, uses))
        else {
            continue;
        };
        let Some(ActionDeclaration::ManifestFile {
            manifest: nested_manifest,
        }) = project.action(nested).map(|action| &action.declaration)
        else {
            continue;
        };
        let pasted_by_nested =
            pasted_inputs_of_action(project, *nested_manifest, actions_being_read);
        for entry in &with.value.entries {
            let TemplatedMappingEntry::Named { name, value } = entry else {
                continue;
            };
            if pasted_by_nested.contains(&name.value.to_ascii_lowercase()) {
                pasted.extend(
                    embedded_expressions(value)
                        .into_iter()
                        .flat_map(|expression| inputs_reaching(&expression.expression)),
                );
            }
        }
    }
    actions_being_read.pop();
    pasted
}
