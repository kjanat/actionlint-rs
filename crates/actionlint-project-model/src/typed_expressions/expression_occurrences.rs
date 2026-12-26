use std::collections::BTreeMap;
use std::collections::HashMap;

use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::type_inference::ContextTypes;
use actionlint_github_actions_expressions::type_inference::ExpressionAnalysis;
use actionlint_github_actions_expressions::type_inference::ExpressionEnvironment;
use actionlint_github_actions_expressions::type_inference::analyze_expression;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::CalledWorkflowSecrets;
use actionlint_workflow_documents::model::ComputedKey;
use actionlint_workflow_documents::model::Concurrency;
use actionlint_workflow_documents::model::Condition;
use actionlint_workflow_documents::model::Container;
use actionlint_workflow_documents::model::ContainerCredentials;
use actionlint_workflow_documents::model::Defaults;
use actionlint_workflow_documents::model::DeploymentEnvironment;
use actionlint_workflow_documents::model::Document;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::EnvironmentVariables;
use actionlint_workflow_documents::model::InterpolatedSegment;
use actionlint_workflow_documents::model::InterpolatedText;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Matrix;
use actionlint_workflow_documents::model::MatrixCombination;
use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::RawValueKind;
use actionlint_workflow_documents::model::RunsOn;
use actionlint_workflow_documents::model::Services;
use actionlint_workflow_documents::model::Snapshot;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Strategy;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMapping;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::TriggerConfiguration;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model::WorkflowCallInputType;

use crate::documents::DocumentId;
use crate::documents::ProjectDocument;
use crate::matrices_of_jobs::MatricesOfJobs;
use crate::project::Project;
use crate::step_sites::StepSite;
use crate::typed_expressions::context_typing::StepSequenceContextTypes;
use crate::typed_expressions::context_typing::job_context_types;
use crate::typed_expressions::context_typing::job_context_types_without_steps;
use crate::typed_expressions::context_typing::manifest_context_types;
use crate::typed_expressions::context_typing::manifest_context_types_without_steps;
use crate::typed_expressions::context_typing::workflow_context_types;
use crate::typed_expressions::types_of_outputs::TypesOfOutputs;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ExpressionOwner<'project> {
    Workflow {
        workflow: &'project Workflow,
    },
    Job {
        workflow: &'project Workflow,
        job: &'project Job,
    },
    Step(StepSite<'project>),
    ActionManifest {
        manifest: &'project ActionManifest,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpressionPlacement {
    WholeValue,
    PartOfInterpolatedText,
    ImplicitCondition,
    MappingKey,
    InsertedMappingValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilledValueDefinition {
    UncheckedValue,
    Number,
    Boolean,
    String {
        field: &'static str,
    },
    MappingOfStrings,
    StringOrObjectWithRequiredProperty {
        field: &'static str,
        required_property: &'static str,
    },
    ObjectWithProperties {
        field: &'static str,
        properties: &'static [&'static str],
    },
    ListOfStrings {
        field: &'static str,
    },
    MatrixAxes,
    MatrixAxisValues,
    MatrixCombinations,
    BooleanInputDefault,
    NumberInputDefault,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExpressionMeaning {
    Analyzed(ExpressionAnalysis),
    NotAnalyzedBecauseOfSyntaxErrors,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionOccurrence<'project> {
    pub document: &'project ProjectDocument,
    pub owner: ExpressionOwner<'project>,
    pub site: ExpressionSite,
    pub placement: ExpressionPlacement,
    pub fills: FilledValueDefinition,
    pub expression: &'project EmbeddedExpression,
    pub enclosing_text: Option<&'project InterpolatedText>,
    pub meaning: ExpressionMeaning,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConditionOccurrence<'project> {
    pub document: &'project ProjectDocument,
    pub owner: ExpressionOwner<'project>,
    pub site: ExpressionSite,
    pub condition: &'project Condition,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct CollectedExpressions<'project> {
    pub(crate) expressions: Vec<ExpressionOccurrence<'project>>,
    pub(crate) conditions: Vec<ConditionOccurrence<'project>>,
}

#[derive(Debug, Clone, Copy)]
struct StepFieldSites {
    name: ExpressionSite,
    condition: ExpressionSite,
    continue_on_error: ExpressionSite,
    timeout_minutes: Option<ExpressionSite>,
    run_script: ExpressionSite,
    working_directory: ExpressionSite,
    shell: Option<ExpressionSite>,
    environment_variables: ExpressionSite,
    inputs: ExpressionSite,
    wait_targets: Option<ExpressionSite>,
    cancel_target: Option<ExpressionSite>,
}

const JOB_STEP_SITES: StepFieldSites = StepFieldSites {
    name: ExpressionSite::JobStepName,
    condition: ExpressionSite::JobStepCondition,
    continue_on_error: ExpressionSite::JobStepContinueOnError,
    timeout_minutes: Some(ExpressionSite::JobStepTimeoutMinutes),
    run_script: ExpressionSite::JobStepRunScript,
    working_directory: ExpressionSite::JobStepWorkingDirectory,
    shell: None,
    environment_variables: ExpressionSite::JobStepEnvironmentVariables,
    inputs: ExpressionSite::JobStepInputs,
    wait_targets: Some(ExpressionSite::JobStepWaitTargets),
    cancel_target: Some(ExpressionSite::JobStepCancelTarget),
};

const COMPOSITE_STEP_SITES: StepFieldSites = StepFieldSites {
    name: ExpressionSite::CompositeStepName,
    condition: ExpressionSite::CompositeStepCondition,
    continue_on_error: ExpressionSite::CompositeStepContinueOnError,
    timeout_minutes: None,
    run_script: ExpressionSite::CompositeStepRunScript,
    working_directory: ExpressionSite::CompositeStepWorkingDirectory,
    shell: Some(ExpressionSite::CompositeStepShell),
    environment_variables: ExpressionSite::CompositeStepEnvironmentVariables,
    inputs: ExpressionSite::CompositeStepInputs,
    wait_targets: None,
    cancel_target: None,
};

#[derive(Debug, Clone, Copy)]
struct ContainerSites {
    container: ExpressionSite,
    environment_variables: ExpressionSite,
    credentials: ExpressionSite,
}

const JOB_CONTAINER_SITES: ContainerSites = ContainerSites {
    container: ExpressionSite::JobContainer,
    environment_variables: ExpressionSite::JobContainerEnvironmentVariables,
    credentials: ExpressionSite::JobContainerCredentials,
};

const SERVICE_CONTAINER_SITES: ContainerSites = ContainerSites {
    container: ExpressionSite::JobServices,
    environment_variables: ExpressionSite::JobServiceEnvironmentVariables,
    credentials: ExpressionSite::JobServiceCredentials,
};

pub(crate) fn collect_expressions<'project>(
    project: &'project Project,
    step_sites: &[StepSite<'project>],
    matrices: &MatricesOfJobs<'project>,
) -> CollectedExpressions<'project> {
    let mut collected = CollectedExpressions::default();
    let outputs = TypesOfOutputs::new(project);
    let mut workflow_contexts = BTreeMap::new();
    for document in project.documents() {
        match document.model() {
            Some(Document::WorkflowFile(workflow)) => {
                let contexts = workflow_context_types(&outputs, document, workflow);
                collect_workflow(
                    &outputs,
                    document,
                    workflow,
                    matrices,
                    &contexts,
                    &mut collected,
                );
                workflow_contexts.insert(document.id(), contexts);
            }
            Some(Document::ActionManifestFile(manifest)) => {
                let mut collector = Collector {
                    document,
                    owner: ExpressionOwner::ActionManifest { manifest },
                    context_types: manifest_context_types(&outputs, document, manifest),
                    collected: &mut collected,
                };
                collector.manifest(manifest);
            }
            None => {}
        }
    }
    let mut sequences: HashMap<(DocumentId, Option<Span>), StepSequenceContextTypes<'_>> =
        HashMap::new();
    for site in step_sites {
        let job_id = match site.owner {
            StepSequenceOwner::Job { job, .. } => Some(job.id.span),
            StepSequenceOwner::CompositeAction { .. } => None,
        };
        let sequence = sequences
            .entry((site.document.id(), job_id))
            .or_insert_with(|| {
                let owner_contexts = match site.owner {
                    StepSequenceOwner::Job { workflow, job } => {
                        let computed;
                        let contexts = match workflow_contexts.get(&site.document.id()) {
                            Some(contexts) => contexts,
                            None => {
                                computed =
                                    workflow_context_types(&outputs, site.document, workflow);
                                &computed
                            }
                        };
                        job_context_types_without_steps(
                            &outputs,
                            site.document,
                            contexts,
                            &matrices.of_job(site.document.id(), job),
                        )
                    }
                    StepSequenceOwner::CompositeAction { manifest } => {
                        manifest_context_types_without_steps(manifest)
                    }
                };
                StepSequenceContextTypes::new(&outputs, site.document, owner_contexts)
            });
        let sites = match site.owner {
            StepSequenceOwner::Job { .. } => JOB_STEP_SITES,
            StepSequenceOwner::CompositeAction { .. } => COMPOSITE_STEP_SITES,
        };
        let mut collector = Collector {
            document: site.document,
            owner: ExpressionOwner::Step(*site),
            context_types: sequence.context_types_of(site),
            collected: &mut collected,
        };
        collector.step(sites, site.step);
    }
    collected
}

fn collect_workflow<'project>(
    outputs: &TypesOfOutputs<'_>,
    document: &'project ProjectDocument,
    workflow: &'project Workflow,
    matrices: &MatricesOfJobs<'project>,
    workflow_contexts: &ContextTypes,
    collected: &mut CollectedExpressions<'project>,
) {
    let mut collector = Collector {
        document,
        owner: ExpressionOwner::Workflow { workflow },
        context_types: workflow_contexts.clone(),
        collected,
    };
    collector.workflow(workflow);
    for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
        let mut collector = Collector {
            document,
            owner: ExpressionOwner::Job { workflow, job },
            context_types: job_context_types(
                outputs,
                document,
                workflow_contexts,
                &matrices.of_job(document.id(), job),
            ),
            collected,
        };
        collector.job(job);
    }
}

struct Collector<'project, 'output> {
    document: &'project ProjectDocument,
    owner: ExpressionOwner<'project>,
    context_types: ContextTypes,
    collected: &'output mut CollectedExpressions<'project>,
}

impl<'project> Collector<'project, '_> {
    fn embedded(
        &mut self,
        site: ExpressionSite,
        placement: ExpressionPlacement,
        expression: &'project EmbeddedExpression,
    ) {
        self.embedded_in(
            site,
            placement,
            FilledValueDefinition::UncheckedValue,
            expression,
            None,
        );
    }

    fn embedded_in(
        &mut self,
        site: ExpressionSite,
        placement: ExpressionPlacement,
        fills: FilledValueDefinition,
        expression: &'project EmbeddedExpression,
        enclosing_text: Option<&'project InterpolatedText>,
    ) {
        let meaning = if expression.syntax_errors.is_empty() {
            let environment = ExpressionEnvironment {
                availability: site.availability(),
                context_types: &self.context_types,
            };
            ExpressionMeaning::Analyzed(analyze_expression(&expression.expression, &environment))
        } else {
            ExpressionMeaning::NotAnalyzedBecauseOfSyntaxErrors
        };
        self.collected.expressions.push(ExpressionOccurrence {
            document: self.document,
            owner: self.owner,
            site,
            placement,
            fills,
            expression,
            enclosing_text,
            meaning,
        });
    }

    fn templated<T>(&mut self, site: ExpressionSite, value: &'project Templated<T>) {
        self.templated_filling(site, FilledValueDefinition::UncheckedValue, value);
    }

    fn templated_filling<T>(
        &mut self,
        site: ExpressionSite,
        fills: FilledValueDefinition,
        value: &'project Templated<T>,
    ) {
        match value {
            Templated::Literal(_) => {}
            Templated::SingleExpression(expression) => {
                self.embedded_in(
                    site,
                    ExpressionPlacement::WholeValue,
                    fills,
                    expression,
                    None,
                );
            }
            Templated::Interpolated(text) => {
                self.interpolated(site, ExpressionPlacement::PartOfInterpolatedText, text);
            }
        }
    }

    fn optional_templated<T>(
        &mut self,
        site: ExpressionSite,
        value: Option<&'project Templated<T>>,
    ) {
        if let Some(value) = value {
            self.templated(site, value);
        }
    }

    fn optional_number<T>(&mut self, site: ExpressionSite, value: Option<&'project Templated<T>>) {
        if let Some(value) = value {
            self.templated_filling(site, FilledValueDefinition::Number, value);
        }
    }

    fn optional_boolean<T>(&mut self, site: ExpressionSite, value: Option<&'project Templated<T>>) {
        if let Some(value) = value {
            self.templated_filling(site, FilledValueDefinition::Boolean, value);
        }
    }

    fn interpolated(
        &mut self,
        site: ExpressionSite,
        placement: ExpressionPlacement,
        text: &'project InterpolatedText,
    ) {
        for segment in &text.segments {
            if let InterpolatedSegment::Expression(expression) = segment {
                self.embedded_in(
                    site,
                    placement,
                    FilledValueDefinition::UncheckedValue,
                    expression,
                    Some(text),
                );
            }
        }
    }

    fn computed_key(&mut self, site: ExpressionSite, key: &'project ComputedKey) {
        match key {
            ComputedKey::SingleExpression(expression) => {
                self.embedded(site, ExpressionPlacement::MappingKey, expression);
            }
            ComputedKey::Interpolated(text) => {
                self.interpolated(site, ExpressionPlacement::MappingKey, text);
            }
        }
    }

    fn raw_value(&mut self, site: ExpressionSite, value: &'project RawValue) {
        match &value.kind {
            RawValueKind::Scalar(_) | RawValueKind::Unavailable => {}
            RawValueKind::SingleExpression(expression) => {
                self.embedded(site, ExpressionPlacement::WholeValue, expression);
            }
            RawValueKind::Interpolated(text) => {
                self.interpolated(site, ExpressionPlacement::PartOfInterpolatedText, text);
            }
            RawValueKind::Sequence(items) => {
                for item in items {
                    self.raw_value(site, item);
                }
            }
            RawValueKind::Mapping(entries) => {
                for entry in entries {
                    if let actionlint_workflow_documents::model::MappingKey::Computed(key) =
                        &entry.key
                    {
                        self.computed_key(site, key);
                    }
                    self.raw_value(site, &entry.value);
                }
            }
        }
    }

    fn inserted_mapping_value(&mut self, site: ExpressionSite, value: &'project RawValue) {
        match &value.kind {
            RawValueKind::SingleExpression(expression) => {
                self.embedded(site, ExpressionPlacement::InsertedMappingValue, expression);
            }
            RawValueKind::Scalar(_)
            | RawValueKind::Interpolated(_)
            | RawValueKind::Sequence(_)
            | RawValueKind::Mapping(_)
            | RawValueKind::Unavailable => self.raw_value(site, value),
        }
    }

    fn mapping_entries<V>(
        &mut self,
        site: ExpressionSite,
        entries: &'project [TemplatedMappingEntry<V>],
        mut value: impl FnMut(&mut Self, &'project V),
    ) {
        for entry in entries {
            match entry {
                TemplatedMappingEntry::Named {
                    value: entry_value, ..
                } => value(self, entry_value),
                TemplatedMappingEntry::ComputedName {
                    name,
                    value: entry_value,
                } => {
                    self.computed_key(site, name);
                    value(self, entry_value);
                }
                TemplatedMappingEntry::Inserted {
                    value: inserted, ..
                } => {
                    self.inserted_mapping_value(site, inserted);
                }
            }
        }
    }

    fn string_mapping<V>(
        &mut self,
        site: ExpressionSite,
        mapping: &'project TemplatedMapping<Templated<V>>,
    ) {
        self.mapping_entries(site, &mapping.entries, |collector, value| {
            collector.templated(site, value);
        });
    }

    fn environment_variables(
        &mut self,
        site: ExpressionSite,
        environment: Option<&'project Templated<EnvironmentVariables>>,
    ) {
        let Some(environment) = environment else {
            return;
        };
        self.templated_filling(site, FilledValueDefinition::MappingOfStrings, environment);
        if let Templated::Literal(mapping) = environment {
            self.mapping_entries(site, &mapping.value.entries, |collector, value| {
                collector.templated_filling(
                    site,
                    FilledValueDefinition::String { field: "env" },
                    value,
                );
            });
        }
    }

    fn templated_list(
        &mut self,
        site: ExpressionSite,
        fills: FilledValueDefinition,
        list: Option<&'project Templated<Vec<Templated<String>>>>,
    ) {
        let Some(list) = list else {
            return;
        };
        self.templated_filling(site, fills, list);
        if let Templated::Literal(items) = list {
            for item in &items.value {
                self.templated(site, item);
            }
        }
    }

    fn condition(&mut self, site: ExpressionSite, condition: Option<&'project Condition>) {
        let Some(condition) = condition else {
            return;
        };
        self.collected.conditions.push(ConditionOccurrence {
            document: self.document,
            owner: self.owner,
            site,
            condition,
        });
        match condition {
            Condition::Implicit(expression) => {
                self.embedded(site, ExpressionPlacement::ImplicitCondition, expression);
            }
            Condition::SingleExpression(expression) => {
                self.embedded(site, ExpressionPlacement::WholeValue, expression);
            }
            Condition::Interpolated(text) => {
                self.interpolated(site, ExpressionPlacement::PartOfInterpolatedText, text);
            }
            Condition::Empty { .. } => {}
        }
    }

    fn workflow(&mut self, workflow: &'project Workflow) {
        self.optional_templated(ExpressionSite::WorkflowRunName, workflow.run_name.as_ref());
        self.environment_variables(
            ExpressionSite::WorkflowEnvironmentVariables,
            workflow.environment_variables.as_ref(),
        );
        self.concurrency(
            ExpressionSite::WorkflowConcurrency,
            workflow.concurrency.as_ref(),
        );
        for trigger in workflow
            .triggers
            .iter()
            .flat_map(|triggers| &triggers.triggers)
        {
            let TriggerConfiguration::WorkflowCall(call) = &trigger.configuration else {
                continue;
            };
            for input in call.inputs.iter().flat_map(|section| &section.declarations) {
                let Some(default) = &input.default else {
                    continue;
                };
                let fills = match input.input_type.as_ref().map(|input_type| input_type.value) {
                    Some(WorkflowCallInputType::Boolean) => {
                        FilledValueDefinition::BooleanInputDefault
                    }
                    Some(WorkflowCallInputType::Number) => {
                        FilledValueDefinition::NumberInputDefault
                    }
                    Some(WorkflowCallInputType::String) | None => {
                        FilledValueDefinition::UncheckedValue
                    }
                };
                self.templated_filling(ExpressionSite::WorkflowCallInputDefault, fills, default);
            }
            for output in call
                .outputs
                .iter()
                .flat_map(|section| &section.declarations)
            {
                self.optional_templated(
                    ExpressionSite::WorkflowCallOutputValue,
                    output.value.as_ref(),
                );
            }
        }
    }

    fn concurrency(&mut self, site: ExpressionSite, concurrency: Option<&'project Concurrency>) {
        match concurrency {
            None => {}
            Some(Concurrency::Group(group)) => self.templated_filling(
                site,
                FilledValueDefinition::StringOrObjectWithRequiredProperty {
                    field: "concurrency",
                    required_property: "group",
                },
                group,
            ),
            Some(Concurrency::Configured(configured)) => {
                if let Some(group) = &configured.group {
                    self.templated_filling(
                        site,
                        FilledValueDefinition::String {
                            field: "concurrency.group",
                        },
                        group,
                    );
                }
                self.optional_templated(site, configured.cancel_in_progress.as_ref());
                self.optional_templated(site, configured.queue.as_ref());
            }
        }
    }

    fn job(&mut self, job: &'project Job) {
        self.optional_templated(ExpressionSite::JobName, job.name.as_ref());
        self.condition(ExpressionSite::JobCondition, job.condition.as_ref());
        self.concurrency(ExpressionSite::JobConcurrency, job.concurrency.as_ref());
        if let Some(strategy) = &job.strategy {
            self.strategy(strategy);
        }
        match &job.kind {
            JobKind::StepRunning(step_running) => {
                if let Some(runs_on) = &step_running.runs_on {
                    self.runs_on(runs_on);
                }
                self.optional_number(
                    ExpressionSite::JobTimeoutMinutes,
                    step_running.timeout_minutes.as_ref(),
                );
                self.optional_number(
                    ExpressionSite::JobCancelTimeoutMinutes,
                    step_running.cancel_timeout_minutes.as_ref(),
                );
                self.optional_boolean(
                    ExpressionSite::JobContinueOnError,
                    step_running.continue_on_error.as_ref(),
                );
                if let Some(container) = &step_running.container {
                    self.container(JOB_CONTAINER_SITES, container);
                }
                if let Some(services) = &step_running.services {
                    self.services(services);
                }
                self.environment_variables(
                    ExpressionSite::JobEnvironmentVariables,
                    step_running.environment_variables.as_ref(),
                );
                if let Some(environment) = &step_running.deployment_environment {
                    self.deployment_environment(environment);
                }
                if let Some(outputs) = &step_running.outputs {
                    self.string_mapping(ExpressionSite::JobOutputValue, outputs);
                }
                self.job_defaults(step_running.defaults.as_ref());
                if let Some(Snapshot::Configured {
                    image_name,
                    condition,
                    ..
                }) = &step_running.snapshot
                {
                    self.optional_templated(
                        ExpressionSite::JobSnapshotImageName,
                        image_name.as_ref(),
                    );
                    self.condition(ExpressionSite::JobSnapshotCondition, condition.as_ref());
                }
            }
            JobKind::ReusableWorkflowCall(call) => {
                if let Some(inputs) = &call.inputs {
                    self.string_mapping(ExpressionSite::ReusableWorkflowCallInput, inputs);
                }
                if let Some(CalledWorkflowSecrets::Passed(secrets)) = &call.secrets {
                    self.string_mapping(ExpressionSite::ReusableWorkflowCallSecret, secrets);
                }
            }
        }
    }

    fn strategy(&mut self, strategy: &'project Templated<Strategy>) {
        let site = ExpressionSite::JobStrategy;
        self.templated(site, strategy);
        let Templated::Literal(strategy) = strategy else {
            return;
        };
        self.optional_templated(site, strategy.value.fail_fast.as_ref());
        self.optional_templated(site, strategy.value.max_parallel.as_ref());
        for inserted in &strategy.value.inserted_values {
            self.inserted_mapping_value(site, inserted);
        }
        let Some(matrix) = &strategy.value.matrix else {
            return;
        };
        self.templated_filling(site, FilledValueDefinition::MatrixAxes, matrix);
        if let Templated::Literal(matrix) = matrix {
            self.matrix(&matrix.value);
        }
    }

    fn matrix(&mut self, matrix: &'project Matrix) {
        let site = ExpressionSite::JobStrategy;
        self.mapping_entries(site, &matrix.axes, |collector, values| {
            collector.templated_filling(site, FilledValueDefinition::MatrixAxisValues, values);
            if let Templated::Literal(values) = values {
                for value in &values.value {
                    collector.raw_value(site, value);
                }
            }
        });
        for combinations in [&matrix.include, &matrix.exclude].into_iter().flatten() {
            self.templated_filling(
                site,
                FilledValueDefinition::MatrixCombinations,
                combinations,
            );
            let Templated::Literal(combinations) = combinations else {
                continue;
            };
            for combination in &combinations.value {
                self.templated(site, combination);
                if let Templated::Literal(combination) = combination {
                    self.combination(&combination.value);
                }
            }
        }
    }

    fn combination(&mut self, combination: &'project MatrixCombination) {
        let site = ExpressionSite::JobStrategy;
        self.mapping_entries(site, combination, |collector, value| {
            collector.raw_value(site, value);
        });
    }

    fn runs_on(&mut self, runs_on: &'project Templated<RunsOn>) {
        let site = ExpressionSite::JobRunsOn;
        self.templated(site, runs_on);
        let Templated::Literal(runs_on) = runs_on else {
            return;
        };
        match &runs_on.value {
            RunsOn::Labels(labels) => {
                for label in labels {
                    self.templated(site, label);
                }
            }
            RunsOn::Group { group, labels } => {
                self.optional_templated(site, group.as_ref());
                self.templated_list(site, FilledValueDefinition::UncheckedValue, labels.as_ref());
            }
        }
    }

    fn container(&mut self, sites: ContainerSites, container: &'project Templated<Container>) {
        self.templated(sites.container, container);
        let Templated::Literal(container) = container else {
            return;
        };
        let Container::Configured(configured) = &container.value else {
            return;
        };
        for value in [
            &configured.image,
            &configured.options,
            &configured.entrypoint,
            &configured.command,
        ] {
            self.optional_templated(sites.container, value.as_ref());
        }
        self.environment_variables(
            sites.environment_variables,
            configured.environment_variables.as_ref(),
        );
        self.templated_list(
            sites.container,
            FilledValueDefinition::ListOfStrings { field: "ports" },
            configured.ports.as_ref(),
        );
        self.templated_list(
            sites.container,
            FilledValueDefinition::ListOfStrings { field: "volumes" },
            configured.volumes.as_ref(),
        );
        if let Some(credentials) = &configured.credentials {
            self.credentials(sites.credentials, credentials);
        }
    }

    fn credentials(
        &mut self,
        site: ExpressionSite,
        credentials: &'project Templated<ContainerCredentials>,
    ) {
        self.templated(site, credentials);
        if let Templated::Literal(credentials) = credentials {
            self.optional_templated(site, credentials.value.username.as_ref());
            self.optional_templated(site, credentials.value.password.as_ref());
        }
    }

    fn services(&mut self, services: &'project Templated<Services>) {
        let site = ExpressionSite::JobServices;
        self.templated(site, services);
        let Templated::Literal(services) = services else {
            return;
        };
        self.mapping_entries(site, &services.value.entries, |collector, container| {
            collector.container(SERVICE_CONTAINER_SITES, container);
        });
    }

    fn deployment_environment(&mut self, environment: &'project Templated<DeploymentEnvironment>) {
        self.templated_filling(
            ExpressionSite::JobDeploymentEnvironment,
            FilledValueDefinition::StringOrObjectWithRequiredProperty {
                field: "environment",
                required_property: "name",
            },
            environment,
        );
        let Templated::Literal(environment) = environment else {
            return;
        };
        if let DeploymentEnvironment::Configured {
            name,
            url,
            deployment,
        } = &environment.value
        {
            self.optional_templated(ExpressionSite::JobDeploymentEnvironmentName, name.as_ref());
            self.optional_templated(ExpressionSite::JobDeploymentEnvironmentUrl, url.as_ref());
            self.optional_templated(
                ExpressionSite::JobDeploymentEnvironment,
                deployment.as_ref(),
            );
        }
    }

    fn job_defaults(&mut self, defaults: Option<&'project Defaults>) {
        let Some(run) = defaults.and_then(|defaults| defaults.run.as_ref()) else {
            return;
        };
        let site = ExpressionSite::JobDefaultsRun;
        self.templated_filling(
            site,
            FilledValueDefinition::ObjectWithProperties {
                field: "defaults.run",
                properties: &["shell", "working-directory"],
            },
            run,
        );
        if let Templated::Literal(run) = run {
            self.optional_templated(site, run.value.shell.as_ref());
            self.optional_templated(site, run.value.working_directory.as_ref());
        }
    }

    fn step(&mut self, sites: StepFieldSites, step: &'project Step) {
        self.optional_templated(sites.name, step.name.as_ref());
        self.optional_boolean(sites.continue_on_error, step.continue_on_error.as_ref());
        match &step.execution {
            StepExecution::RunScript(run) => {
                self.condition(sites.condition, run.condition.as_ref());
                if let Some(site) = sites.timeout_minutes {
                    self.optional_number(site, run.timeout_minutes.as_ref());
                }
                self.environment_variables(
                    sites.environment_variables,
                    run.environment_variables.as_ref(),
                );
                self.optional_templated(sites.run_script, run.script.as_ref());
                self.optional_templated(sites.working_directory, run.working_directory.as_ref());
                if let Some(site) = sites.shell {
                    self.optional_templated(site, run.shell.as_ref());
                }
            }
            StepExecution::UsesAction(uses_step) => {
                self.condition(sites.condition, uses_step.condition.as_ref());
                if let Some(site) = sites.timeout_minutes {
                    self.optional_number(site, uses_step.timeout_minutes.as_ref());
                }
                self.environment_variables(
                    sites.environment_variables,
                    uses_step.environment_variables.as_ref(),
                );
                if let Some(inputs) = &uses_step.inputs {
                    self.templated_filling(
                        sites.inputs,
                        FilledValueDefinition::MappingOfStrings,
                        inputs,
                    );
                    if let Templated::Literal(inputs) = inputs {
                        self.string_mapping(sites.inputs, &inputs.value);
                    }
                }
            }
            StepExecution::WaitForBackgroundSteps(wait) => {
                if let Some(site) = sites.wait_targets {
                    self.optional_templated(site, wait.step_ids.as_ref());
                }
            }
            StepExecution::CancelBackgroundStep(cancel) => {
                if let Some(site) = sites.cancel_target {
                    self.optional_templated(site, cancel.step_id.as_ref());
                }
            }
            StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => {}
        }
    }

    fn manifest(&mut self, manifest: &'project ActionManifest) {
        for input in manifest
            .inputs
            .iter()
            .flat_map(|section| &section.declarations)
        {
            self.optional_templated(ExpressionSite::ActionInputDefault, input.default.as_ref());
        }
        for output in manifest
            .outputs
            .iter()
            .flat_map(|section| &section.declarations)
        {
            self.optional_templated(ExpressionSite::ActionOutputValue, output.value.given());
        }
        let Some(runs) = &manifest.runs else {
            return;
        };
        let lifecycle = ExpressionSite::ActionLifecycleCondition;
        match &runs.execution {
            ActionExecution::Container(container) => {
                for argument in container
                    .arguments
                    .iter()
                    .flat_map(|arguments| &arguments.value)
                {
                    self.templated(ExpressionSite::ContainerActionArgument, argument);
                }
                self.environment_variables(
                    ExpressionSite::ContainerActionEnvironmentVariables,
                    container.environment_variables.as_ref(),
                );
                self.condition(lifecycle, container.pre_condition.as_ref());
                self.condition(lifecycle, container.post_condition.as_ref());
            }
            ActionExecution::JavaScript(javascript) => {
                self.condition(lifecycle, javascript.pre_condition.as_ref());
                self.condition(lifecycle, javascript.post_condition.as_ref());
            }
            ActionExecution::Composite(_)
            | ActionExecution::Plugin(_)
            | ActionExecution::Undetermined => {}
        }
    }
}
