use actionlint_github_actions_expressions::builtin_context_types::{
    github_context_type, github_context_type_with_event, job_context_type, runner_context_type,
    secrets_context_type, strategy_context_type, string_map_type,
};
use actionlint_github_actions_expressions::constant_evaluation::{
    ConstantValue, evaluate_constant,
};
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::type_inference::{
    ContextTypes, ExpressionEnvironment, analyze_expression,
};
use actionlint_github_actions_expressions::value_types::{ObjectType, ValueType};
use actionlint_workflow_documents::model::{
    ActionExecution, ActionManifest, Job, JobKind, Matrix, MatrixCombination, RawValue,
    RawValueKind, ScalarValue, Step, StepExecution, StepSequenceItems, StepSequenceOwner,
    Templated, TemplatedMappingEntry, TriggerConfiguration, Workflow, WorkflowCallInputType,
    WorkflowDispatchInputDefinition, WorkflowDispatchInputType, WorkflowDispatchInputs,
    steps_in_sequence,
};
use actionlint_workflow_documents::model_queries::{
    MatrixDomains, MatrixKeyValues, matrix_domains_of,
};

use crate::documents::ProjectDocument;
use crate::github_event_payloads::documented_event_payload_type;
use crate::project::Project;
use crate::step_sites::{StepPosition, StepSite};
use crate::uses_sites::{UsesResolution, UsesSiteId};

fn base_context_types() -> ContextTypes {
    ContextTypes::new()
        .with_context(ContextName::Github, github_context_type())
        .with_context(ContextName::Env, string_map_type())
        .with_context(ContextName::Vars, string_map_type())
        .with_context(ContextName::Secrets, secrets_context_type())
        .with_context(ContextName::Runner, runner_context_type())
        .with_context(ContextName::Job, job_context_type())
        .with_context(ContextName::Strategy, strategy_context_type())
        .with_context(ContextName::Matrix, ObjectType::strict().into_value_type())
        .with_context(ContextName::Needs, ObjectType::strict().into_value_type())
        .with_context(ContextName::Steps, ObjectType::strict().into_value_type())
        .with_context(ContextName::Inputs, ObjectType::strict().into_value_type())
}

pub(crate) fn workflow_context_types(
    project: &Project,
    document: &ProjectDocument,
    workflow: &Workflow,
) -> ContextTypes {
    base_context_types()
        .with_context(ContextName::Github, workflow_github_type(workflow))
        .with_context(ContextName::Inputs, workflow_inputs_type(workflow))
        .with_context(
            ContextName::Jobs,
            jobs_context_type(project, document, workflow),
        )
}

pub(crate) fn job_context_types(
    project: &Project,
    document: &ProjectDocument,
    workflow_contexts: &ContextTypes,
    workflow: &Workflow,
    job: &Job,
) -> ContextTypes {
    let all_steps = match &job.kind {
        JobKind::StepRunning(step_running) => step_running
            .steps
            .as_ref()
            .map_or(&[][..], |steps| steps.items.as_slice()),
        JobKind::ReusableWorkflowCall(_) => &[],
    };
    job_context_types_without_steps(project, document, workflow_contexts, workflow, job)
        .with_context(
            ContextName::Steps,
            steps_context_type(
                project,
                document,
                StepSequenceItems::WithParallelGroups(all_steps),
            ),
        )
}

pub(crate) fn job_context_types_without_steps(
    project: &Project,
    document: &ProjectDocument,
    workflow_contexts: &ContextTypes,
    workflow: &Workflow,
    job: &Job,
) -> ContextTypes {
    let strategy_contexts = workflow_contexts.clone().with_context(
        ContextName::Needs,
        needs_context_type(project, document, workflow, job),
    );
    let matrix = MatrixValueTyping {
        strategy_contexts: &strategy_contexts,
    }
    .matrix_context_type(job);
    strategy_contexts.with_context(ContextName::Matrix, matrix)
}

pub(crate) fn manifest_context_types(
    project: &Project,
    document: &ProjectDocument,
    manifest: &ActionManifest,
) -> ContextTypes {
    let composite_steps = match manifest.runs.as_ref().map(|runs| &runs.execution) {
        Some(ActionExecution::Composite(composite)) => composite
            .steps
            .as_ref()
            .map_or(&[][..], |steps| steps.value.as_slice()),
        Some(
            ActionExecution::JavaScript(_)
            | ActionExecution::Container(_)
            | ActionExecution::Plugin(_)
            | ActionExecution::Undetermined,
        )
        | None => &[],
    };
    manifest_context_types_without_steps(manifest).with_context(
        ContextName::Steps,
        steps_context_type(
            project,
            document,
            StepSequenceItems::StepsOnly(composite_steps),
        ),
    )
}

pub(crate) fn manifest_context_types_without_steps(manifest: &ActionManifest) -> ContextTypes {
    let inputs = manifest
        .inputs
        .iter()
        .flat_map(|section| &section.declarations)
        .fold(ObjectType::strict(), |object, input| {
            object.with_property(&input.id.value, ValueType::String)
        });
    base_context_types()
        .with_context(ContextName::Inputs, inputs.into_value_type())
        .with_context(ContextName::Matrix, ObjectType::loose().into_value_type())
}

pub(crate) struct StepSequenceContextTypes<'project> {
    project: &'project Project,
    document: &'project ProjectDocument,
    owner: StepSequenceOwner<'project>,
    owner_contexts: ContextTypes,
    earlier_steps: ObjectType,
    typed_items: usize,
}

impl<'project> StepSequenceContextTypes<'project> {
    pub(crate) fn new(
        project: &'project Project,
        document: &'project ProjectDocument,
        owner: StepSequenceOwner<'project>,
        owner_contexts: ContextTypes,
    ) -> Self {
        Self {
            project,
            document,
            owner,
            owner_contexts,
            earlier_steps: ObjectType::strict(),
            typed_items: 0,
        }
    }

    pub(crate) fn types_the_sequence_of(&self, site: &StepSite<'_>) -> bool {
        match (self.owner, site.owner) {
            (
                StepSequenceOwner::Job { job: typed, .. },
                StepSequenceOwner::Job { job: requested, .. },
            ) => std::ptr::eq(typed, requested),
            (
                StepSequenceOwner::CompositeAction { manifest: typed },
                StepSequenceOwner::CompositeAction {
                    manifest: requested,
                },
            ) => std::ptr::eq(typed, requested),
            (StepSequenceOwner::Job { .. }, StepSequenceOwner::CompositeAction { .. })
            | (StepSequenceOwner::CompositeAction { .. }, StepSequenceOwner::Job { .. }) => false,
        }
    }

    pub(crate) fn context_types_of(&mut self, site: &StepSite<'_>) -> ContextTypes {
        let earlier = match site.position {
            StepPosition::Sequential { earlier } => earlier,
            StepPosition::InsideParallelGroup { earlier_than_group } => earlier_than_group,
        };
        self.type_earlier_steps(earlier);
        self.owner_contexts.clone().with_context(
            ContextName::Steps,
            self.earlier_steps.clone().into_value_type(),
        )
    }

    pub(crate) fn type_earlier_steps(&mut self, earlier: StepSequenceItems<'_>) -> usize {
        let item_count = match earlier {
            StepSequenceItems::StepsOnly(items) => items.len(),
            StepSequenceItems::WithParallelGroups(items) => items.len(),
        };
        if item_count < self.typed_items {
            self.earlier_steps = ObjectType::strict();
            self.typed_items = 0;
        }
        let untyped_items = match earlier {
            StepSequenceItems::StepsOnly(items) => {
                StepSequenceItems::StepsOnly(items.get(self.typed_items..).unwrap_or_default())
            }
            StepSequenceItems::WithParallelGroups(items) => StepSequenceItems::WithParallelGroups(
                items.get(self.typed_items..).unwrap_or_default(),
            ),
        };
        let steps = steps_in_sequence(untyped_items);
        self.typed_items = item_count;
        for step in &steps {
            if let Some(id) = &step.id {
                let earlier_steps =
                    std::mem::replace(&mut self.earlier_steps, ObjectType::strict());
                self.earlier_steps = earlier_steps.with_property(
                    &id.value,
                    step_entry_type(self.project, self.document, step),
                );
            }
        }
        steps.len()
    }
}

/// The runner sets `github.event.inputs` of a `workflow_dispatch` run to the declared inputs as
/// strings, and the Go implementation types it so.
///
/// - [`type_bindings.go`, line 47][dispatch-input-types]
///
/// [dispatch-input-types]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/contexts/type_bindings.go#L47
fn workflow_github_type(workflow: &Workflow) -> ValueType {
    let mut dispatch_inputs = None;
    for trigger in workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
    {
        if let TriggerConfiguration::WorkflowDispatch(dispatch) = &trigger.configuration
            && let Some(WorkflowDispatchInputs::Declared(section)) =
                dispatch.inputs.as_ref().map(|entry| &entry.inputs)
        {
            dispatch_inputs = Some(section.declarations.iter().fold(
                dispatch_inputs.unwrap_or_else(ObjectType::strict),
                |inputs, input| inputs.with_property(&input.name.value, ValueType::String),
            ));
        }
    }
    let event = documented_event_payload_type(workflow).unwrap_or_else(ObjectType::loose);
    let event = match dispatch_inputs {
        Some(inputs) => event.with_property("inputs", inputs.into_value_type()),
        None => event,
    };
    github_context_type_with_event(event.into_value_type())
}

fn workflow_inputs_type(workflow: &Workflow) -> ValueType {
    let mut inputs = ObjectType::strict();
    for trigger in workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
    {
        match &trigger.configuration {
            TriggerConfiguration::WorkflowCall(call) => {
                for input in call.inputs.iter().flat_map(|section| &section.declarations) {
                    let value_type =
                        match input.input_type.as_ref().map(|input_type| input_type.value) {
                            Some(WorkflowCallInputType::Boolean) => ValueType::Boolean,
                            Some(WorkflowCallInputType::Number) => ValueType::Number,
                            Some(WorkflowCallInputType::String) => ValueType::String,
                            None => ValueType::Any,
                        };
                    inputs = add_merged_property(inputs, &input.name.value, value_type);
                }
            }
            TriggerConfiguration::WorkflowDispatch(dispatch) => {
                let Some(WorkflowDispatchInputs::Declared(section)) =
                    dispatch.inputs.as_ref().map(|entry| &entry.inputs)
                else {
                    continue;
                };
                for input in &section.declarations {
                    let input_type = match &input.definition {
                        WorkflowDispatchInputDefinition::Mapping(properties) => properties
                            .input_type
                            .as_ref()
                            .map(|input_type| input_type.value),
                        WorkflowDispatchInputDefinition::Null => None,
                    };
                    let value_type = match input_type {
                        Some(WorkflowDispatchInputType::Boolean) => ValueType::Boolean,
                        Some(WorkflowDispatchInputType::Number) => ValueType::Number,
                        Some(
                            WorkflowDispatchInputType::String
                            | WorkflowDispatchInputType::Choice
                            | WorkflowDispatchInputType::Environment,
                        )
                        | None => ValueType::String,
                    };
                    inputs = add_merged_property(inputs, &input.name.value, value_type);
                }
            }
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Webhook(_)
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::RepositoryDispatch(_) => {}
        }
    }
    inputs.into_value_type()
}

fn add_merged_property(object: ObjectType, name: &str, value_type: ValueType) -> ObjectType {
    let merged = match object.property(name) {
        Some(existing) => existing.value_type.merged_with(&value_type),
        None => value_type,
    };
    object.with_property(name, merged)
}

fn job_result_type(outputs: ValueType) -> ValueType {
    ObjectType::strict()
        .with_property("outputs", outputs)
        .with_property("result", ValueType::String)
        .into_value_type()
}

fn job_outputs_type(project: &Project, document: &ProjectDocument, job: &Job) -> ValueType {
    match &job.kind {
        JobKind::StepRunning(step_running) => {
            let Some(outputs) = &step_running.outputs else {
                return ObjectType::strict().into_value_type();
            };
            outputs
                .entries
                .iter()
                .filter_map(|entry| match entry {
                    TemplatedMappingEntry::Named { name, .. } => Some(name.value.as_str()),
                    TemplatedMappingEntry::ComputedName { .. }
                    | TemplatedMappingEntry::Inserted { .. } => None,
                })
                .fold(ObjectType::strict(), |object, name| {
                    object.with_property(name, ValueType::String)
                })
                .into_value_type()
        }
        JobKind::ReusableWorkflowCall(call) => {
            let Some(uses) = &call.uses else {
                return string_map_type();
            };
            let Some(UsesResolution::ReusableWorkflow(callee)) =
                project.uses_resolution(UsesSiteId::job(document.id(), uses))
            else {
                return string_map_type();
            };
            let Some(callee) = project.document(callee).and_then(ProjectDocument::workflow) else {
                return string_map_type();
            };
            reusable_workflow_outputs_type(callee)
        }
    }
}

fn reusable_workflow_outputs_type(workflow: &Workflow) -> ValueType {
    let mut object = ObjectType::strict();
    for trigger in workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
    {
        if let TriggerConfiguration::WorkflowCall(call) = &trigger.configuration {
            for output in call
                .outputs
                .iter()
                .flat_map(|section| &section.declarations)
            {
                object = object.with_property(&output.name.value, ValueType::String);
            }
        }
    }
    object.into_value_type()
}

fn jobs_context_type(
    project: &Project,
    document: &ProjectDocument,
    workflow: &Workflow,
) -> ValueType {
    workflow
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .fold(ObjectType::strict(), |object, job| {
            object.with_property(
                &job.id.value,
                job_result_type(job_outputs_type(project, document, job)),
            )
        })
        .into_value_type()
}

fn needs_context_type(
    project: &Project,
    document: &ProjectDocument,
    workflow: &Workflow,
    job: &Job,
) -> ValueType {
    let all_jobs: Vec<&Job> = workflow.jobs.iter().flat_map(|jobs| &jobs.jobs).collect();
    let mut needs = ObjectType::strict();
    for needed in job.needs.iter().flat_map(|needs| &needs.job_ids) {
        let outputs = all_jobs
            .iter()
            .find(|candidate| candidate.id.value.eq_ignore_ascii_case(&needed.value))
            .map_or_else(string_map_type, |needed_job| {
                job_outputs_type(project, document, needed_job)
            });
        needs = needs.with_property(&needed.value, job_result_type(outputs));
    }
    needs.into_value_type()
}

struct MatrixValueTyping<'contexts> {
    strategy_contexts: &'contexts ContextTypes,
}

impl MatrixValueTyping<'_> {
    fn matrix_context_type(&self, job: &Job) -> ValueType {
        let Some(strategy) = &job.strategy else {
            return ObjectType::strict().into_value_type();
        };
        let Templated::Literal(strategy) = strategy else {
            return ObjectType::loose().into_value_type();
        };
        match &strategy.value.matrix {
            None => ObjectType::strict().into_value_type(),
            Some(Templated::Literal(matrix)) => {
                self.literal_matrix_type(&matrix.value, &matrix_domains_of(job))
            }
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                ObjectType::loose().into_value_type()
            }
        }
    }

    fn literal_matrix_type(&self, matrix: &Matrix, domains: &MatrixDomains<'_>) -> ValueType {
        let mut object = ObjectType::strict();
        for axis in &matrix.axes {
            match axis {
                TemplatedMappingEntry::Named { name, value } => {
                    let element = match value {
                        Templated::Literal(values) => values
                            .value
                            .iter()
                            .map(|value| self.raw_value_type(value))
                            .reduce(|merged, value| merged.merged_with(&value))
                            .unwrap_or(ValueType::Any),
                        Templated::SingleExpression(expression) => {
                            match self.expression_type(&expression.expression) {
                                ValueType::Array(array) => array.element().clone(),
                                ValueType::Any
                                | ValueType::Null
                                | ValueType::Boolean
                                | ValueType::Number
                                | ValueType::String
                                | ValueType::Object(_) => ValueType::Any,
                            }
                        }
                        Templated::Interpolated(_) => ValueType::Any,
                    };
                    object = add_merged_property(object, &name.value, element);
                }
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => {
                    return ObjectType::loose().into_value_type();
                }
            }
        }
        match &matrix.include {
            None => {}
            Some(Templated::Literal(combinations)) => {
                for combination in &combinations.value {
                    let Templated::Literal(combination) = combination else {
                        return ObjectType::loose().into_value_type();
                    };
                    match self.add_combination(object, &combination.value, domains) {
                        Some(extended) => object = extended,
                        None => return ObjectType::loose().into_value_type(),
                    }
                }
            }
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                return ObjectType::loose().into_value_type();
            }
        }
        object.into_value_type()
    }

    fn add_combination(
        &self,
        mut object: ObjectType,
        combination: &MatrixCombination,
        domains: &MatrixDomains<'_>,
    ) -> Option<ObjectType> {
        for entry in combination {
            let TemplatedMappingEntry::Named { name, value } = entry else {
                return None;
            };
            if the_domain_lists_the_value(domains, &name.value, value) {
                object = add_merged_property(object, &name.value, self.raw_value_type(value));
            }
        }
        Some(object)
    }

    fn raw_value_type(&self, value: &RawValue) -> ValueType {
        match &value.kind {
            RawValueKind::Scalar(ScalarValue::Null) => ValueType::Null,
            RawValueKind::Scalar(ScalarValue::Boolean(_)) => ValueType::Boolean,
            RawValueKind::Scalar(ScalarValue::Number(_)) => ValueType::Number,
            RawValueKind::Scalar(ScalarValue::String(_)) | RawValueKind::Interpolated(_) => {
                ValueType::String
            }
            RawValueKind::SingleExpression(expression) => {
                self.expression_type(&expression.expression)
            }
            RawValueKind::Unavailable => ValueType::Any,
            RawValueKind::Sequence(items) => ValueType::array_of(
                items
                    .iter()
                    .map(|item| self.raw_value_type(item))
                    .reduce(|merged, item| merged.merged_with(&item))
                    .unwrap_or(ValueType::Any),
            ),
            RawValueKind::Mapping(entries) => {
                let mut object = ObjectType::strict();
                for entry in entries {
                    let actionlint_workflow_documents::model::MappingKey::Literal(key) = &entry.key
                    else {
                        return ObjectType::loose().into_value_type();
                    };
                    object = object.with_property(&key.value, self.raw_value_type(&entry.value));
                }
                object.into_value_type()
            }
        }
    }

    fn expression_type(&self, expression: &Expression) -> ValueType {
        if let ConstantValue::Known(value) = evaluate_constant(expression) {
            return ValueType::of_json_value(&value);
        }
        analyze_expression(
            expression,
            &ExpressionEnvironment {
                availability: ExpressionSite::JobStrategy.availability(),
                context_types: self.strategy_contexts,
            },
        )
        .value_type
    }
}

/// Whether the domain of the key lists this value of an `include` entry. A domain lists equal
/// values once, and equal values have the same type.
///
/// GitHub keeps the original value of a combination that an entry extends.
///
/// ```yaml
/// value: [1, 2]
/// include: [{ value: '1', extra: added }]   # run 51800636743 kept the number 1
/// ```
fn the_domain_lists_the_value(domains: &MatrixDomains<'_>, name: &str, value: &RawValue) -> bool {
    let MatrixDomains::Keys(keys) = domains else {
        return true;
    };
    keys.iter()
        .filter(|domain| domain.name.eq_ignore_ascii_case(name))
        .all(|domain| match &domain.values {
            MatrixKeyValues::Enumerated(values) => {
                values.iter().any(|held| std::ptr::eq(*held, value))
            }
            MatrixKeyValues::Undetermined => true,
        })
}

fn steps_context_type(
    project: &Project,
    document: &ProjectDocument,
    earlier: StepSequenceItems<'_>,
) -> ValueType {
    steps_in_sequence(earlier)
        .into_iter()
        .filter_map(|step| step.id.as_ref().map(|id| (id, step)))
        .fold(ObjectType::strict(), |object, (id, step)| {
            object.with_property(&id.value, step_entry_type(project, document, step))
        })
        .into_value_type()
}

fn step_entry_type(project: &Project, document: &ProjectDocument, step: &Step) -> ValueType {
    ObjectType::strict()
        .with_property("outputs", step_outputs_type(project, document, step))
        .with_property("outcome", ValueType::String)
        .with_property("conclusion", ValueType::String)
        .into_value_type()
}

fn step_outputs_type(project: &Project, document: &ProjectDocument, step: &Step) -> ValueType {
    let StepExecution::UsesAction(uses_step) = &step.execution else {
        return string_map_type();
    };
    let Some(uses) = &uses_step.uses else {
        return string_map_type();
    };
    let Some(UsesResolution::Action(action)) =
        project.uses_resolution(UsesSiteId::step(document.id(), uses))
    else {
        return string_map_type();
    };
    let Some(action) = project.action(action) else {
        return string_map_type();
    };
    let Some(manifest) = project.manifest_of_action(action) else {
        return string_map_type();
    };
    let declared = manifest
        .outputs
        .iter()
        .flat_map(|section| &section.declarations)
        .fold(declared_outputs_base(manifest), |object, output| {
            object.with_property(&output.id.value, ValueType::String)
        });
    declared.into_value_type()
}

/// A composite action maps only its declared outputs.
///
/// - [`CompositeActionHandler.cs`, line 204][composite-outputs]
///
/// [composite-outputs]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/CompositeActionHandler.cs#L204
fn declared_outputs_base(manifest: &ActionManifest) -> ObjectType {
    let composite = manifest
        .runs
        .as_ref()
        .is_some_and(|runs| matches!(runs.execution, ActionExecution::Composite(_)));
    if composite {
        ObjectType::strict()
    } else {
        ObjectType::map_of(ValueType::String)
    }
}

#[cfg(test)]
mod tests {
    use actionlint_github_actions_expressions::context_names::ContextName;
    use actionlint_github_actions_expressions::value_types::ValueType;
    use actionlint_workflow_documents::model::{DocumentKind, StepSequenceOwner};
    use indoc::formatdoc;

    use super::{
        StepSequenceContextTypes, job_context_types_without_steps, workflow_context_types,
    };
    use crate::documents::DocumentRole;
    use crate::project::ProjectBuilder;
    use crate::step_sites::{StepPosition, step_sites_of};

    #[test]
    fn a_step_sequence_types_each_step_once_and_extends_the_steps_context_in_order() {
        const STEP_COUNT: usize = 256;
        let steps: String = (0..STEP_COUNT)
            .map(|index| {
                format!(
                    concat!("      - id: step{index}\n", "        run: echo ok\n",),
                    index = index
                )
            })
            .collect();
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "workflow.yml",
                formatdoc!(
                    r#"
                        on: push
                        jobs:
                          test:
                            runs-on: ubuntu-latest
                            steps:
                        {steps}"#
                ),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let project = builder.build();
        let sites = step_sites_of(&project);
        similar_asserts::assert_eq!(actual: sites.len(), expected: STEP_COUNT);
        let StepSequenceOwner::Job { workflow, job } = sites[0].owner else {
            panic!()
        };
        let workflow_contexts = workflow_context_types(&project, sites[0].document, workflow);
        let owner_contexts = job_context_types_without_steps(
            &project,
            sites[0].document,
            &workflow_contexts,
            workflow,
            job,
        );
        let mut sequence = StepSequenceContextTypes::new(
            &project,
            sites[0].document,
            sites[0].owner,
            owner_contexts,
        );
        let mut typed_steps = 0;
        for site in &sites {
            assert!(sequence.types_the_sequence_of(site));
            let StepPosition::Sequential { earlier } = site.position else {
                panic!()
            };
            typed_steps += sequence.type_earlier_steps(earlier);
        }
        similar_asserts::assert_eq!(actual: typed_steps, expected: STEP_COUNT - 1);
        let last = sequence.context_types_of(&sites[STEP_COUNT - 1]);
        let ValueType::Object(steps_context) = last.type_of(ContextName::Steps) else {
            panic!()
        };
        let mut step_ids: Vec<&str> = steps_context
            .properties()
            .map(|property| property.spelling.as_str())
            .collect();
        step_ids.sort_unstable();
        let mut earlier_step_ids: Vec<String> = (0..STEP_COUNT - 1)
            .map(|index| format!("step{index}"))
            .collect();
        earlier_step_ids.sort_unstable();
        similar_asserts::assert_eq!(actual: step_ids, expected: earlier_step_ids);
        let StepPosition::Sequential { earlier } = sites[2].position else {
            panic!()
        };
        similar_asserts::assert_eq!(actual: sequence.type_earlier_steps(earlier), expected: 2);
        let ValueType::Object(steps_context) = sequence
            .context_types_of(&sites[2])
            .type_of(ContextName::Steps)
        else {
            panic!()
        };
        similar_asserts::assert_eq!(
            actual: steps_context
                .properties()
                .map(|property| property.spelling.as_str())
                .collect::<Vec<_>>(),
            expected: ["step0", "step1"]
        );
    }
}
