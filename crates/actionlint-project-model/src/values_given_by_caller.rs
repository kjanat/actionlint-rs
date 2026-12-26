use std::collections::BTreeMap;

use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::known_references::substituted;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::runner_values::StringConversion;
use actionlint_github_actions_expressions::runner_values::convert_to_predicate_string;
use actionlint_github_actions_expressions::runner_values::runner_text_of_yaml_number;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::LiteralActionInput;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::StepInputs;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMapping;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model::WorkflowCallInputType;
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;
use actionlint_workflow_documents::model_queries::runner_operating_system_of_job;

use crate::call_graph::workflow_call_configuration;

/// An action that computes the input of the next one from its own can double the text with each
/// call.
const LONGEST_COMPUTED_INPUT_IN_BYTES: usize = 21_000;

/// The values that a call gives to the conditions of the called file, as far as they are known
/// before a run: its inputs, and the operating system of its runner.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ValuesGivenByCaller {
    inputs: BTreeMap<String, RunnerExpressionValue>,
    runner_operating_system: Option<&'static str>,
}

impl ValuesGivenByCaller {
    pub(crate) fn known_value(&self, path: &[&str]) -> Option<RunnerExpressionValue> {
        match path {
            ["inputs", name] => self.inputs.get(*name).cloned(),
            ["runner", "os"] => self
                .runner_operating_system
                .map(|name| RunnerExpressionValue::String(name.to_owned())),
            [..] => None,
        }
    }

    pub(crate) fn on_the_runner_of(self, job: &Job) -> Self {
        Self {
            runner_operating_system: runner_operating_system_name(runner_operating_system_of_job(
                job,
            )),
            ..self
        }
    }

    pub(crate) fn without_inputs(self) -> Self {
        Self {
            inputs: BTreeMap::new(),
            ..self
        }
    }

    /// The runner gives a composite action each value of `with` as a string, then the default of
    /// each other declared input, and an empty string for one without a default.
    ///
    /// - [`ActionRunner.cs`, lines 176 to 219][load-inputs]
    ///
    /// [load-inputs]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/ActionRunner.cs#L176-L219
    pub(crate) fn given_to_an_action(
        &self,
        supplied: Option<&Templated<StepInputs>>,
        manifest: &ActionManifest,
    ) -> Self {
        let declarations = manifest
            .inputs
            .iter()
            .flat_map(|section| &section.declarations);
        let supplied = SuppliedInputs::written_as(supplied);
        let inputs = declarations.filter_map(|declaration| {
            let value = match supplied.value_of(&declaration.id.value) {
                SuppliedInput::Unknown => None,
                SuppliedInput::Written(value) => self.text_of(value),
                SuppliedInput::Absent => match &declaration.default {
                    Some(default) => Self::default().text_of(default),
                    None => Some(String::new()),
                },
            };
            Some((
                declaration.id.value.to_ascii_lowercase(),
                RunnerExpressionValue::String(value?),
            ))
        });
        Self {
            inputs: inputs.collect(),
            runner_operating_system: self.runner_operating_system,
        }
    }

    /// GitHub gives an input the value of `with`, then its default, and `false`, `0` or an empty
    /// string after its type when it has neither.
    ///
    /// - [`WorkflowTemplateConverter.cs`, lines 2139 to 2156][input-values]
    /// - [`WorkflowTemplateConverter.cs`, lines 2254 to 2263][default-by-type]
    ///
    /// [input-values]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L2139-L2156
    /// [default-by-type]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L2254-L2263
    pub(crate) fn given_to_a_workflow(
        &self,
        supplied: Option<&TemplatedMapping<Templated<ScalarValue>>>,
        workflow: &Workflow,
    ) -> Self {
        let declarations = workflow_call_configuration(workflow)
            .and_then(|trigger| trigger.configuration)
            .and_then(|configuration| configuration.inputs.as_ref())
            .into_iter()
            .flat_map(|section| &section.declarations);
        let supplied = SuppliedInputs::of(supplied);
        let inputs = declarations.filter_map(|declaration| {
            let input_type = declaration.input_type.as_ref()?.value;
            let value = match supplied.value_of(&declaration.name.value) {
                SuppliedInput::Unknown => None,
                SuppliedInput::Written(value) => self.typed_value_of(value, input_type),
                SuppliedInput::Absent => match &declaration.default {
                    Some(default) => Self::default().typed_value_of(default, input_type),
                    None => Some(match input_type {
                        WorkflowCallInputType::String => {
                            RunnerExpressionValue::String(String::new())
                        }
                        WorkflowCallInputType::Boolean => RunnerExpressionValue::Boolean(false),
                        WorkflowCallInputType::Number => RunnerExpressionValue::Number(0.0),
                    }),
                },
            };
            Some((declaration.name.value.to_ascii_lowercase(), value?))
        });
        Self {
            inputs: inputs.collect(),
            runner_operating_system: None,
        }
    }

    fn evaluated<T>(&self, value: &Templated<T>) -> Option<RunnerExpressionValue> {
        let Templated::SingleExpression(expression) = value else {
            return None;
        };
        if !expression.syntax_errors.is_empty() {
            return None;
        }
        match evaluate_constant(&substituted(&expression.expression, &|path| {
            self.known_value(path)
        })) {
            ConstantValue::Known(RunnerExpressionValue::String(text))
                if text.len() > LONGEST_COMPUTED_INPUT_IN_BYTES =>
            {
                None
            }
            ConstantValue::Known(value) => Some(value),
            ConstantValue::DependsOnRuntime => None,
        }
    }

    fn text_of(&self, value: &Templated<LiteralActionInput>) -> Option<String> {
        if let Some(input) = value.literal() {
            return input.text_that_the_action_receives();
        }
        match convert_to_predicate_string(&self.evaluated(value)?) {
            StringConversion::Determined(text) => Some(text),
            StringConversion::Undetermined => None,
        }
    }

    /// A `string` input takes a string, a number, a boolean or `null`, which reads as empty text.
    /// Each other type takes its own values. `probe-null-literal-for-string-input.yml` of the
    /// probes `2026-12-08-reusable-workflow-calls` ran.
    ///
    /// - A value for a `string` input is read as a string:
    ///   [`WorkflowTemplateConverter.cs`, lines 2023 to 2073][typed-inputs]
    /// - The text of a number, a boolean or `null`:
    ///   [`TemplateEvaluator.cs`, lines 346 to 357][text-of-a-literal]
    ///
    /// [typed-inputs]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L2023-L2073
    /// [text-of-a-literal]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L346-L357
    fn typed_value_of(
        &self,
        value: &Templated<ScalarValue>,
        input_type: WorkflowCallInputType,
    ) -> Option<RunnerExpressionValue> {
        let value = match (value.literal(), input_type) {
            (Some(ScalarValue::Number(number)), WorkflowCallInputType::String) => {
                RunnerExpressionValue::String(runner_text_of_yaml_number(*number)?)
            }
            (Some(ScalarValue::Number(number)), _) => RunnerExpressionValue::Number(*number),
            (Some(ScalarValue::String(text)), _) => RunnerExpressionValue::String(text.clone()),
            (Some(ScalarValue::Boolean(value)), _) => RunnerExpressionValue::Boolean(*value),
            (Some(ScalarValue::Null), _) => RunnerExpressionValue::Null,
            (None, _) => self.evaluated(value)?,
        };
        match (input_type, &value) {
            (WorkflowCallInputType::String, _) => match convert_to_predicate_string(&value) {
                StringConversion::Determined(text) => Some(RunnerExpressionValue::String(text)),
                StringConversion::Undetermined => None,
            },
            (WorkflowCallInputType::Boolean, RunnerExpressionValue::Boolean(_))
            | (WorkflowCallInputType::Number, RunnerExpressionValue::Number(_)) => Some(value),
            (WorkflowCallInputType::Boolean | WorkflowCallInputType::Number, _) => None,
        }
    }
}

enum SuppliedInput<'call, V> {
    Written(&'call V),
    Absent,
    Unknown,
}

enum SuppliedInputs<'call, V> {
    Named(Vec<(&'call str, &'call V)>),
    WithNamesDecidedAtRuntime,
}

impl<'call, V> SuppliedInputs<'call, V> {
    fn of(mapping: Option<&'call TemplatedMapping<V>>) -> Self {
        mapping
            .into_iter()
            .flat_map(|mapping| &mapping.entries)
            .map(|entry| match entry {
                TemplatedMappingEntry::Named { name, value } => Some((name.value.as_str(), value)),
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
            .collect::<Option<Vec<_>>>()
            .map_or(Self::WithNamesDecidedAtRuntime, Self::Named)
    }

    fn written_as(mapping: Option<&'call Templated<TemplatedMapping<V>>>) -> Self {
        match mapping {
            None => Self::Named(Vec::new()),
            Some(Templated::Literal(mapping)) => Self::of(Some(&mapping.value)),
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                Self::WithNamesDecidedAtRuntime
            }
        }
    }

    fn value_of(&self, input: &str) -> SuppliedInput<'call, V> {
        match self {
            Self::WithNamesDecidedAtRuntime => SuppliedInput::Unknown,
            Self::Named(entries) => entries
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(input))
                .map_or(SuppliedInput::Absent, |(_, value)| {
                    SuppliedInput::Written(value)
                }),
        }
    }
}

/// - [`runner.os`][runner-context]
///
/// [runner-context]: https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#runner-context
fn runner_operating_system_name(operating_system: RunnerOperatingSystem) -> Option<&'static str> {
    match operating_system {
        RunnerOperatingSystem::Linux | RunnerOperatingSystem::LinuxWithoutDockerDaemon => {
            Some("Linux")
        }
        RunnerOperatingSystem::MacOs => Some("macOS"),
        RunnerOperatingSystem::Windows => Some("Windows"),
        RunnerOperatingSystem::Undetermined => None,
    }
}
