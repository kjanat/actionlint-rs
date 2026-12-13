use std::collections::{BTreeSet, HashMap};

use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_types::{TaintSource, tainted_values_in_rendered_text};
use actionlint_project_model::{
    ActionDeclaration, DocumentId, Project, ProjectDocument, UsesResolution, UsesSiteId,
};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, StepWith,
    StepWithView,
};
use actionlint_workflow_model::{
    InheritedEnvironment, StepExecution, Templated, TemplatedMappingEntry,
};

use crate::expression_rule_support::{quoted_list, source_span};
use crate::script_value_outcomes::{
    composite_steps, embedded_expressions, environment_variables_reaching, inputs_reaching,
    pasted_script_expressions, tainted_input_defaults,
};

pub struct UntrustedActionInput;

pub const UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT: RuleCode = RuleCode::new(
    "untrusted-value-pasted-into-action-script",
    Severity::Error,
    GithubRunEffect::NoEffectOnTheRun,
);

pub const SECRET_PASTED_INTO_ACTION_SCRIPT: RuleCode = RuleCode::new(
    "secret-pasted-into-action-script",
    Severity::Error,
    GithubRunEffect::NoEffectOnTheRun,
);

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
        let pasted_inputs = PastedInputsOfActions::new(context.project())
            .of_action(*manifest)
            .inputs;
        let untrusted_defaults_of_the_calling_action = context
            .scope()
            .document
            .action_manifest()
            .map(tainted_input_defaults)
            .unwrap_or_default();
        for entry in &inputs.value.entries {
            let TemplatedMappingEntry::Named { name, value } = entry else {
                continue;
            };
            if !pasted_inputs.contains(&name.value.to_ascii_lowercase()) {
                continue;
            }
            for expression in embedded_expressions(value) {
                for forwarded in inputs_reaching(&expression.expression) {
                    let Some(sources) = untrusted_defaults_of_the_calling_action.get(&forwarded)
                    else {
                        continue;
                    };
                    for source in sources {
                        let (code, statement) = match source {
                            TaintSource::UntrustedEventInput { paths } => (
                                &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
                                format!(
                                    "the default of input \"{forwarded}\" holds untrusted input {}, and action \"{}\" pastes input \"{}\" into a script",
                                    quoted_list(paths.iter().map(String::as_str)),
                                    subject.uses.text.value,
                                    name.value
                                ),
                            ),
                            TaintSource::Secret { name: secret } => (
                                &SECRET_PASTED_INTO_ACTION_SCRIPT,
                                format!(
                                    "the default of input \"{forwarded}\" holds secret \"{secret}\", and action \"{}\" pastes input \"{}\" into a script",
                                    subject.uses.text.value, name.value
                                ),
                            ),
                        };
                        report.report(
                            code,
                            expression.delimited_span,
                            DiagnosticWording::stating(statement).with_help(
                                "pass the value to a step through an environment variable, or let the action read the input from its environment",
                            ),
                        );
                    }
                }
                for variable in environment_variables_reaching(&expression.expression) {
                    for source in
                        taint_of_environment_variable(&context.inherited().environment, &variable)
                    {
                        let (code, statement) = match &source {
                            TaintSource::UntrustedEventInput { paths } => (
                                &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
                                format!(
                                    "variable \"{variable}\" holds untrusted input {}, and action \"{}\" pastes input \"{}\" into a script",
                                    quoted_list(paths.iter().map(String::as_str)),
                                    subject.uses.text.value,
                                    name.value
                                ),
                            ),
                            TaintSource::Secret { name: secret } => (
                                &SECRET_PASTED_INTO_ACTION_SCRIPT,
                                format!(
                                    "variable \"{variable}\" holds secret \"{secret}\", and action \"{}\" pastes input \"{}\" into a script",
                                    subject.uses.text.value, name.value
                                ),
                            ),
                        };
                        report.report(
                            code,
                            expression.delimited_span,
                            DiagnosticWording::stating(statement).with_help(
                                "pass the value to a step through an environment variable, or let the action read the input from its environment",
                            ),
                        );
                    }
                }
                for tainted in tainted_values_in_rendered_text(&expression.expression) {
                    let (code, statement) = match &tainted.source {
                        TaintSource::UntrustedEventInput { paths } => (
                            &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
                            format!(
                                "{} is untrusted input, and action \"{}\" pastes input \"{}\" into a script, where it can run as code",
                                quoted_list(paths.iter().map(String::as_str)),
                                subject.uses.text.value,
                                name.value
                            ),
                        ),
                        TaintSource::Secret { name: secret } => (
                            &SECRET_PASTED_INTO_ACTION_SCRIPT,
                            format!(
                                "action \"{}\" pastes input \"{}\" into a script, where tracing and error messages can show secret \"{secret}\"",
                                subject.uses.text.value, name.value
                            ),
                        ),
                    };
                    report.report(
                        code,
                        source_span(expression, tainted.span),
                        DiagnosticWording::stating(statement).with_help(
                            "pass the value to a step through an environment variable, or let the action read the input from its environment",
                        ),
                    );
                }
            }
        }
    }
}

/// The untrusted values and secrets in the value of the innermost `env` declaration of `variable`.
fn taint_of_environment_variable(
    environment: &InheritedEnvironment<'_>,
    variable: &str,
) -> Vec<TaintSource> {
    for block in environment.blocks().iter().rev() {
        let Templated::Literal(mapping) = block else {
            continue;
        };
        let declared = mapping.value.entries.iter().find_map(|entry| match entry {
            TemplatedMappingEntry::Named { name, value }
                if name.value.eq_ignore_ascii_case(variable) =>
            {
                Some(value)
            }
            TemplatedMappingEntry::Named { .. }
            | TemplatedMappingEntry::ComputedName { .. }
            | TemplatedMappingEntry::Inserted { .. } => None,
        });
        if let Some(value) = declared {
            return embedded_expressions(value)
                .into_iter()
                .flat_map(|expression| tainted_values_in_rendered_text(&expression.expression))
                .map(|tainted| tainted.source)
                .collect();
        }
    }
    Vec::new()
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
        let steps = composite_steps(manifest);
        let mut pasted = PastedInputs {
            inputs: steps
                .iter()
                .flat_map(|step| pasted_script_expressions(step))
                .flat_map(inputs_reaching)
                .collect(),
            cut_short_by_a_call_cycle: false,
        };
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
                    pasted.inputs.extend(
                        embedded_expressions(value)
                            .into_iter()
                            .flat_map(|expression| inputs_reaching(&expression.expression)),
                    );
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
