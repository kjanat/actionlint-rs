use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_actions_expressions::taint::{TaintSource, tainted_values_in_rendered_text};
use actionlint_project_model::{
    ActionDeclaration, DocumentId, InheritedEnvironment, Project, ProjectDocument, UsesResolution,
    UsesSiteId,
};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, ScopeOwner,
};
use actionlint_rule_analysis::subjects::{StepWith, StepWithView};
use actionlint_workflow_documents::model::{
    Step, StepExecution, Templated, TemplatedMappingEntry, UsesActionStep,
};

use crate::expression_rule_support::{quoted_list, source_span};
use crate::script_value_outcomes::{
    WrittenOutputs, embedded_expressions, environment_variables_reaching,
    inputs_of_the_action_reaching, pasted_script_expressions, step_outputs_reaching,
    steps_of_composite_action, tainted_input_defaults,
};

pub struct UntrustedActionInput;

pub const UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT: RuleCode =
    RuleCode::new("untrusted-value-pasted-into-action-script", Severity::Error);

pub const SECRET_PASTED_INTO_ACTION_SCRIPT: RuleCode =
    RuleCode::new("secret-pasted-into-action-script", Severity::Error)
        .disabled_until_the_configuration_enables_it();

impl Rule for UntrustedActionInput {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "untrusted-action-input",
        "Report untrusted input and secrets that a step passes to an action input which the action pastes into script text",
        &[
            &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
            &SECRET_PASTED_INTO_ACTION_SCRIPT,
        ],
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
        let pasted_inputs = inputs_that_the_action_pastes(context, *manifest);
        let untrusted_defaults_of_the_calling_action =
            untrusted_defaults_of_the_calling_action(context);
        for entry in &inputs.value.entries {
            let TemplatedMappingEntry::Named { name, value } = entry else {
                continue;
            };
            if !pasted_inputs.contains(&name.value.to_ascii_lowercase()) {
                continue;
            }
            for expression in embedded_expressions(value) {
                let uses = subject.uses.text.value.as_str();
                let input = name.value.as_str();
                let forwarded_inputs = context
                    .scope()
                    .document
                    .action_manifest()
                    .map(|calling| inputs_of_the_action_reaching(calling, &expression.expression))
                    .unwrap_or_default();
                for forwarded in forwarded_inputs {
                    let Some(sources) = untrusted_defaults_of_the_calling_action.get(&forwarded)
                    else {
                        continue;
                    };
                    for source in sources {
                        let (code, wording) = pasted_value_wording(
                            source,
                            &PastedValueOrigin::DefaultOfInput(&forwarded),
                            uses,
                            input,
                        );
                        report.report(code, expression.delimited_span, wording);
                    }
                }
                for variable in environment_variables_reaching(&expression.expression) {
                    for source in
                        taint_of_environment_variable(&context.inherited().environment, &variable)
                    {
                        let (code, wording) = pasted_value_wording(
                            &source,
                            &PastedValueOrigin::EnvironmentVariable(&variable),
                            uses,
                            input,
                        );
                        report.report(code, expression.delimited_span, wording);
                    }
                }
                for (step_id, output) in step_outputs_reaching(&expression.expression) {
                    let Some(producer) = earlier_step_with_id(context, &step_id) else {
                        continue;
                    };
                    let environment = &context.inherited().environment;
                    for source in taint_of_step_output(context, producer, &output, environment) {
                        let (code, wording) = pasted_value_wording(
                            &source,
                            &PastedValueOrigin::StepOutput(&step_id),
                            uses,
                            input,
                        );
                        report.report(code, expression.delimited_span, wording);
                    }
                }
                for tainted in tainted_values_in_rendered_text(&expression.expression) {
                    let (code, wording) = pasted_value_wording(
                        &tainted.source,
                        &PastedValueOrigin::TheArgument,
                        uses,
                        input,
                    );
                    report.report(code, source_span(expression, tainted.span), wording);
                }
            }
        }
    }
}

enum PastedValueOrigin<'name> {
    TheArgument,
    DefaultOfInput(&'name str),
    EnvironmentVariable(&'name str),
    StepOutput(&'name str),
}

fn pasted_value_wording(
    source: &TaintSource,
    origin: &PastedValueOrigin<'_>,
    uses: &str,
    input: &str,
) -> (&'static RuleCode, DiagnosticWording) {
    let (code, value, statement) = match (source, origin) {
        (TaintSource::UntrustedEventInput { paths }, PastedValueOrigin::TheArgument) => (
            &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
            quoted_list(paths.iter().map(String::as_str)),
            "untrusted input goes into a script of the called action, where it can run as code",
        ),
        (TaintSource::Secret { name }, PastedValueOrigin::TheArgument) => (
            &SECRET_PASTED_INTO_ACTION_SCRIPT,
            format!("secret \"{name}\""),
            "a secret goes into a script of the called action, where tracing and error messages can show it",
        ),
        (
            TaintSource::UntrustedEventInput { paths },
            PastedValueOrigin::DefaultOfInput(forwarded),
        ) => (
            &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
            format!(
                "the default of input \"{forwarded}\", {}",
                quoted_list(paths.iter().map(String::as_str))
            ),
            "the default of an input holds untrusted input, and the called action puts it into a script",
        ),
        (TaintSource::Secret { name }, PastedValueOrigin::DefaultOfInput(forwarded)) => (
            &SECRET_PASTED_INTO_ACTION_SCRIPT,
            format!("the default of input \"{forwarded}\", secret \"{name}\""),
            "the default of an input holds a secret, and the called action puts it into a script",
        ),
        (
            TaintSource::UntrustedEventInput { paths },
            PastedValueOrigin::EnvironmentVariable(variable),
        ) => (
            &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
            format!(
                "variable \"{variable}\", {}",
                quoted_list(paths.iter().map(String::as_str))
            ),
            "an environment variable holds untrusted input, and the called action puts it into a script",
        ),
        (TaintSource::UntrustedEventInput { paths }, PastedValueOrigin::StepOutput(step)) => (
            &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
            format!(
                "an output of step \"{step}\", {}",
                quoted_list(paths.iter().map(String::as_str))
            ),
            "a step output holds untrusted input, and the called action puts it into a script",
        ),
        (TaintSource::Secret { name }, PastedValueOrigin::StepOutput(step)) => (
            &SECRET_PASTED_INTO_ACTION_SCRIPT,
            format!("an output of step \"{step}\", secret \"{name}\""),
            "a step output holds a secret, and the called action puts it into a script",
        ),
        (TaintSource::Secret { name }, PastedValueOrigin::EnvironmentVariable(variable)) => (
            &SECRET_PASTED_INTO_ACTION_SCRIPT,
            format!("variable \"{variable}\", secret \"{name}\""),
            "an environment variable holds a secret, and the called action puts it into a script",
        ),
    };
    (
        code,
        DiagnosticWording::stating(statement).with_help(format!(
            "action \"{uses}\" pastes input \"{input}\" ({value}) into a script. pass the value to a step through an environment variable, or let the action read the input from its environment"
        )),
    )
}

fn earlier_step_with_id<'project>(
    context: &RuleContext<'project, StepWith>,
    id: &str,
) -> Option<&'project Step> {
    let scope = context.scope();
    let ScopeOwner::Steps(owner) = scope.owner else {
        return None;
    };
    scope
        .document
        .earlier_steps_with_id(owner, context.preceding().position, id)
        .filter(|step| {
            step.id
                .as_ref()
                .is_some_and(|step_id| step_id.value.eq_ignore_ascii_case(id))
        })
        .last()
}

/// The steps that call one action share its pasted inputs.
fn inputs_that_the_action_pastes(
    context: &RuleContext<'_, StepWith>,
    manifest: DocumentId,
) -> Rc<BTreeSet<String>> {
    context.shared_reading(manifest, || {
        PastedInputsOfActions::new(context.project())
            .of_action(manifest)
            .inputs
    })
}

/// The steps of one document share the defaults of its inputs.
fn untrusted_defaults_of_the_calling_action(
    context: &RuleContext<'_, StepWith>,
) -> Rc<BTreeMap<String, Vec<TaintSource>>> {
    let calling_document = context.scope().document;
    context.shared_reading(calling_document.id(), || {
        calling_document
            .action_manifest()
            .map(tainted_input_defaults)
            .unwrap_or_default()
    })
}

/// The expressions that read an output of one step share what its script writes.
fn outputs_that_the_step_writes(
    context: &RuleContext<'_, StepWith>,
    producer: &Step,
) -> Rc<Option<WrittenOutputs>> {
    context.shared_reading((context.scope().document.id(), producer.span), || {
        WrittenOutputs::of(producer)
    })
}

/// The untrusted values and secrets that can reach output `output` of `producer`: those in the
/// values it writes, or, when the written text is unknown, those in its environment.
fn taint_of_step_output(
    context: &RuleContext<'_, StepWith>,
    producer: &Step,
    output: &str,
    inherited: &InheritedEnvironment<'_>,
) -> Vec<TaintSource> {
    if let Some(values) = outputs_that_the_step_writes(context, producer)
        .as_ref()
        .as_ref()
        .and_then(|written| written.values_of(producer, output))
    {
        return values
            .into_iter()
            .flat_map(tainted_values_in_rendered_text)
            .map(|tainted| tainted.source)
            .collect();
    }
    let StepExecution::RunScript(run) = &producer.execution else {
        return Vec::new();
    };
    inherited
        .blocks()
        .iter()
        .map(|block| block.variables())
        .chain(run.environment_variables.as_ref())
        .filter_map(|block| match block {
            Templated::Literal(mapping) => Some(&mapping.value.entries),
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        })
        .flatten()
        .filter_map(|entry| match entry {
            TemplatedMappingEntry::Named { value, .. } => Some(value),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        })
        .flat_map(embedded_expressions)
        .flat_map(|expression| tainted_values_in_rendered_text(&expression.expression))
        .map(|tainted| tainted.source)
        .collect()
}

fn step_environment_value<'step>(
    uses_step: &'step UsesActionStep,
    variable: &str,
) -> Option<&'step Templated<String>> {
    let Some(Templated::Literal(mapping)) = &uses_step.environment_variables else {
        return None;
    };
    mapping.value.entries.iter().find_map(|entry| match entry {
        TemplatedMappingEntry::Named { name, value }
            if name.value.eq_ignore_ascii_case(variable) =>
        {
            Some(value)
        }
        TemplatedMappingEntry::Named { .. }
        | TemplatedMappingEntry::ComputedName { .. }
        | TemplatedMappingEntry::Inserted { .. } => None,
    })
}

/// The untrusted values and secrets in the value of the innermost `env` declaration of `variable`.
fn taint_of_environment_variable(
    environment: &InheritedEnvironment<'_>,
    variable: &str,
) -> Vec<TaintSource> {
    environment
        .blocks()
        .iter()
        .rev()
        .find_map(|block| block.first_value_named(variable))
        .into_iter()
        .flat_map(embedded_expressions)
        .flat_map(|expression| tainted_values_in_rendered_text(&expression.expression))
        .map(|tainted| tainted.source)
        .collect()
}

/// The inputs that each action pastes into a script, also through a `with` value of a nested
/// action that pastes that value.
struct PastedInputsOfActions<'project> {
    project: &'project Project,
    actions_being_read: Vec<DocumentId>,
    complete_results: HashMap<DocumentId, BTreeSet<String>>,
}

struct PastedInputs {
    inputs: BTreeSet<String>,
    cut_short_by_a_call_cycle: bool,
}

impl<'project> PastedInputsOfActions<'project> {
    fn new(project: &'project Project) -> Self {
        Self {
            project,
            actions_being_read: Vec::new(),
            complete_results: HashMap::new(),
        }
    }

    fn of_action(&mut self, manifest_document: DocumentId) -> PastedInputs {
        if let Some(inputs) = self.complete_results.get(&manifest_document) {
            return PastedInputs {
                inputs: inputs.clone(),
                cut_short_by_a_call_cycle: false,
            };
        }
        if self.actions_being_read.contains(&manifest_document) {
            return PastedInputs {
                inputs: BTreeSet::new(),
                cut_short_by_a_call_cycle: true,
            };
        }
        let project = self.project;
        let Some(manifest) = project
            .document(manifest_document)
            .and_then(ProjectDocument::action_manifest)
        else {
            return PastedInputs {
                inputs: BTreeSet::new(),
                cut_short_by_a_call_cycle: false,
            };
        };
        self.actions_being_read.push(manifest_document);
        let steps = steps_of_composite_action(manifest);
        let mut pasted = PastedInputs {
            inputs: steps
                .iter()
                .flat_map(|step| pasted_script_expressions(step))
                .flat_map(|expression| inputs_of_the_action_reaching(manifest, expression))
                .collect(),
            cut_short_by_a_call_cycle: false,
        };
        for step in steps {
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
            let pasted_by_nested = self.of_action(*nested_manifest);
            pasted.cut_short_by_a_call_cycle |= pasted_by_nested.cut_short_by_a_call_cycle;
            for entry in &with.value.entries {
                let TemplatedMappingEntry::Named { name, value } = entry else {
                    continue;
                };
                if pasted_by_nested
                    .inputs
                    .contains(&name.value.to_ascii_lowercase())
                {
                    for expression in embedded_expressions(value) {
                        pasted.inputs.extend(inputs_of_the_action_reaching(
                            manifest,
                            &expression.expression,
                        ));
                        for variable in environment_variables_reaching(&expression.expression) {
                            pasted.inputs.extend(
                                step_environment_value(uses_step, &variable)
                                    .into_iter()
                                    .flat_map(embedded_expressions)
                                    .flat_map(|bound| {
                                        inputs_of_the_action_reaching(manifest, &bound.expression)
                                    }),
                            );
                        }
                    }
                }
            }
        }
        self.actions_being_read.pop();
        if !pasted.cut_short_by_a_call_cycle {
            self.complete_results
                .insert(manifest_document, pasted.inputs.clone());
        }
        pasted
    }
}

#[cfg(test)]
mod tests {
    use actionlint_project_model::{Action, ActionIdentity, DocumentRole, ProjectBuilder};
    use actionlint_workflow_documents::model::DocumentKind;

    use super::*;
    use crate::readings_of_each_occurrence::readings_of_each_occurrence;

    #[test]
    fn the_steps_that_call_one_action_with_one_output_share_what_was_read_of_both() {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                ".github/workflows/ci.yml",
                include_str!("fixtures/two-steps-with-one-output-in-their-inputs-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let manifest = builder
            .add_document(
                "tool/action.yml",
                include_str!("fixtures/script-with-a-pasted-input-action.yml"),
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "tool".to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        let calls: Vec<UsesSiteId> = builder.uses_sites().iter().map(|site| site.id).collect();
        for call in calls {
            builder
                .resolve_uses(call, UsesResolution::Action(action))
                .unwrap();
        }
        let of_each_step = readings_of_each_occurrence(&builder.build(), |context| {
            let Resolution::Resolved(Action {
                declaration: ActionDeclaration::ManifestFile { manifest },
                ..
            }) = context.callee()
            else {
                panic!("no manifest");
            };
            let producer = earlier_step_with_id(context, "title").unwrap();
            (
                inputs_that_the_action_pastes(context, *manifest),
                untrusted_defaults_of_the_calling_action(context),
                outputs_that_the_step_writes(context, producer),
            )
        });
        let [first, second] = of_each_step.as_slice() else {
            panic!("{} steps", of_each_step.len());
        };
        similar_asserts::assert_eq!(
            actual: (first.0.iter().map(String::as_str).collect::<Vec<_>>(), first.2.is_some()),
            expected: (vec!["text"], true)
        );
        similar_asserts::assert_eq!(
            actual: [
                Rc::ptr_eq(&first.0, &second.0),
                Rc::ptr_eq(&first.1, &second.1),
                Rc::ptr_eq(&first.2, &second.2),
            ],
            expected: [true, true, true]
        );
    }
}
