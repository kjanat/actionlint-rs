use actionlint_diagnostic::{DiagnosticWording, GithubRejection, Severity};
use actionlint_github_actions_expressions::builtin_functions::{BuiltinFunction, ParameterType};
use actionlint_github_actions_expressions::constant_evaluation::{
    ConstantValue, evaluate_constant,
};
use actionlint_github_actions_expressions::expression_problems::ExpressionProblemKind;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::step_shells::default_shell_that_the_matrix_of_the_job_leaves_empty;
use actionlint_project_model::typed_expressions::{
    ExpressionMeaning, ExpressionOccurrence, ExpressionOwner, FilledValueDefinition,
};
use actionlint_rule_analysis::rule_interface::{
    GithubReading, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::Expression;
use actionlint_source_text::Span;

use crate::context_availability::site_description;
use crate::expression_rule_support::{
    analyzed_problems, quoted_short_visible_text, receiver_of_property_at, source_span,
};
use crate::script_value_outcomes::embedded_expressions;

pub struct ExpressionType;

pub const ARGUMENT_TYPE_MISMATCH: RuleCode = RuleCode::new("argument-type", Severity::Error);

pub const ARGUMENT_CONTENT_UNUSED: RuleCode =
    RuleCode::new("argument-content-unused", Severity::Warning).reporting_text_without_effect();

pub const OPERAND_TYPE_MISMATCH: RuleCode = RuleCode::new("operand-type", Severity::Error);

pub const RESULT_TYPE_MISMATCH: RuleCode = RuleCode::new("result-type", Severity::Error)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const INPUT_DEFAULT_RESULT_TYPE_MISMATCH: RuleCode =
    RuleCode::new("input-default-result-type", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

impl Rule for ExpressionType {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "expression-type",
        "Report expression operands and function arguments whose type makes the result meaningless or the evaluation fail",
        &[
            &ARGUMENT_TYPE_MISMATCH,
            &ARGUMENT_CONTENT_UNUSED,
            &OPERAND_TYPE_MISMATCH,
            &RESULT_TYPE_MISMATCH,
            &INPUT_DEFAULT_RESULT_TYPE_MISMATCH,
        ],
    );

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        check_result_type(subject, context, report);
        for problem in analyzed_problems(subject) {
            let (code, message): (_, DiagnosticWording) = match &problem.kind {
                ExpressionProblemKind::ArgumentTypeMismatch {
                    function,
                    argument_position,
                    expected,
                    found,
                } => match argument_failure(*function) {
                    ArgumentFailure::EvaluationFails => (
                        &ARGUMENT_TYPE_MISMATCH,
                        format!(
                            "argument {argument_position} of {}() must be {} but has type {found}",
                            function.canonical_name(),
                            parameter_description(*expected)
                        )
                        .into(),
                    ),
                    ArgumentFailure::ContentUnused => (
                        &ARGUMENT_CONTENT_UNUSED,
                        DiagnosticWording::stating(format!(
                            "argument {argument_position} of {}() has type {found}, which the runner accepts, and the result does not depend on its content",
                            function.canonical_name()
                        ))
                        .with_help(format!(
                            "pass {} as argument {argument_position}",
                            parameter_description(*expected)
                        )),
                    ),
                },
                ExpressionProblemKind::PropertyAccessOnNonObject { property, found } => (
                    &OPERAND_TYPE_MISMATCH,
                    property_of_a_value_without_properties(subject, problem.span, property, found),
                ),
                ExpressionProblemKind::PropertyFilterOnNonObjectElements { property, element } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "property \"{property}\" is read from filtered elements of type {element}, which have no properties"
                    )
                    .into(),
                ),
                ExpressionProblemKind::ObjectFilterOnPrimitive { found } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "the object filter \".*\" applies to arrays and objects, but this value has type {found}"
                    )
                    .into(),
                ),
                ExpressionProblemKind::UnknownContext { .. }
                | ExpressionProblemKind::UnknownProperty { .. }
                | ExpressionProblemKind::UndocumentedProperty { .. }
                | ExpressionProblemKind::UnknownFunction { .. }
                | ExpressionProblemKind::InvalidConfigurationVariableName { .. }
                | ExpressionProblemKind::ContextNotAvailable { .. }
                | ExpressionProblemKind::SpecialFunctionNotAvailable { .. }
                | ExpressionProblemKind::FunctionNameWithoutCall { .. }
                | ExpressionProblemKind::WrongArgumentCount { .. }
                | ExpressionProblemKind::EvenArgumentCountForCase { .. }
                | ExpressionProblemKind::FormatPlaceholderWithoutArgument { .. }
                | ExpressionProblemKind::InvalidFormatString { .. }
                | ExpressionProblemKind::FormatArgumentNotReferenced { .. }
                | ExpressionProblemKind::UnsupportedFormatSpecifier { .. }
                | ExpressionProblemKind::InvalidJsonArgument { .. }
                | ExpressionProblemKind::JsonMemberCollision { .. }
                | ExpressionProblemKind::LenientJsonArgument => continue,
            };
            report.report(code, source_span(subject.expression, problem.span), message);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArgumentFailure {
    EvaluationFails,
    ContentUnused,
}

/// In the runner, `Contains`, `StartsWith` and `EndsWith` return false, `Join` skips an object and
/// a composite separator, and `Format` writes the kind name for a composite format string. `Case`
/// throws, and `FromJson` parses the kind name.
///
/// - `Contains`: [`Contains.cs`, line 41][contains-returns-false]
/// - `StartsWith`: [`StartsWith.cs`, line 27][starts-with-returns-false]
/// - `EndsWith`: [`EndsWith.cs`, line 27][ends-with-returns-false]
/// - `Join` with an object: [`Join.cs`, lines 68 to 71][join-skips-object]
/// - `Join` with a composite separator: [`Join.cs`, line 39][join-skips-separator]
/// - `Format`: [`Format.cs`, line 17][format-kind-name]
/// - `Case`: [`Case.cs`, line 29][case-throws]
/// - `FromJson`: [`FromJson.cs`, line 16][from-json-kind-name]
///
/// [contains-returns-false]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/Contains.cs#L41
/// [starts-with-returns-false]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/StartsWith.cs#L27
/// [ends-with-returns-false]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/EndsWith.cs#L27
/// [join-skips-object]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/Join.cs#L68-L71
/// [join-skips-separator]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/Join.cs#L39
/// [format-kind-name]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/Format.cs#L17
/// [case-throws]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/Case.cs#L29
/// [from-json-kind-name]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/FromJson.cs#L16
fn property_of_a_value_without_properties(
    subject: &ExpressionOccurrence<'_>,
    property_span: Span,
    property: &str,
    found: &ValueType,
) -> DiagnosticWording {
    let value = receiver_of_property_at(&subject.expression.expression, property_span)
        .and_then(|receiver| {
            subject
                .expression
                .text
                .get(receiver.span.start().to_usize()..receiver.span.end().to_usize())
        })
        .and_then(quoted_short_visible_text)
        .unwrap_or_else(|| "this value".to_owned());
    let kind = match found {
        ValueType::String => "text",
        ValueType::Number => "a number",
        ValueType::Boolean => "true or false",
        ValueType::Null => "null",
        ValueType::Array(_) => "a list",
        ValueType::Any | ValueType::Object(_) => "a value without properties",
    };
    DiagnosticWording::stating(format!(
        "{value} is {kind}, so \".{property}\" is always empty"
    ))
}

fn argument_failure(function: BuiltinFunction) -> ArgumentFailure {
    match function {
        BuiltinFunction::Contains
        | BuiltinFunction::StartsWith
        | BuiltinFunction::EndsWith
        | BuiltinFunction::Join
        | BuiltinFunction::Format => ArgumentFailure::ContentUnused,
        BuiltinFunction::Case
        | BuiltinFunction::FromJson
        | BuiltinFunction::HashFiles
        | BuiltinFunction::ToJson
        | BuiltinFunction::Success
        | BuiltinFunction::Always
        | BuiltinFunction::Cancelled
        | BuiltinFunction::Failure => ArgumentFailure::EvaluationFails,
    }
}

fn parameter_description(expected: ParameterType) -> &'static str {
    match expected {
        ParameterType::AnyValue => "any value",
        ParameterType::PrimitiveValue => "a string, number, boolean or null",
        ParameterType::ArrayOrPrimitiveValue => "an array, string, number, boolean or null",
        ParameterType::BooleanValue => "a boolean",
    }
}

const RUNS_ON_MAPPING_KEYS: [&str; 2] = ["group", "labels"];

/// When GitHub reads the value of a field, and what it does with a value of the wrong type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldReading {
    /// GitHub reads the field when it starts the run, and fails the run before any job.
    AtRunStartup,
    /// The runner reads the field for its job, and fails the job.
    ForTheJob,
    /// The runner reads the field for its step, and fails the step.
    ForTheStep,
    /// The runner logs an error, and runs the step without a timeout.
    StepTimeoutTheRunnerIgnores,
    /// The runner reads the field only after the step failed, logs an error, and reads false.
    StepContinueOnErrorTheRunnerIgnores,
}

impl FieldReading {
    fn github_reading(self) -> GithubReading {
        match self {
            Self::AtRunStartup | Self::ForTheJob | Self::ForTheStep => {
                GithubReading::Rejected(GithubRejection::WhereGithubEvaluatesThePlace)
            }
            Self::StepTimeoutTheRunnerIgnores | Self::StepContinueOnErrorTheRunnerIgnores => {
                GithubReading::AcceptedAndIgnored
            }
        }
    }

    fn consequence(self) -> &'static str {
        match self {
            Self::AtRunStartup => "GitHub fails the run at startup",
            Self::ForTheJob => "the runner fails the job",
            Self::ForTheStep => "the runner fails the step",
            Self::StepTimeoutTheRunnerIgnores => "the runner runs the step without a timeout",
            Self::StepContinueOnErrorTheRunnerIgnores => "the runner reads false if the step fails",
        }
    }
}

/// GitHub fails the run at startup for a value of the wrong type in `strategy`, a job
/// `timeout-minutes` or `continue-on-error`, `environment`, `runs-on` or `concurrency`. The job
/// fails at "Set up job" for one in `defaults.run`, the job `env` or a container's `ports`.
///
/// ```yaml
/// timeout-minutes: ${{ github.sha }}
/// ```
///
/// On a step, the runner logs "An error occurred when attempting to determine the step timeout"
/// and runs the step, and it reads `continue-on-error` only after the step failed.
///
/// - the step timeout: [`StepsRunner.cs`, lines 299 to 313][step-timeout]
/// - the step `continue-on-error`: [`ExecutionContext.cs`, lines 1424 to 1441][step-continue]
///
/// [step-timeout]: https://github.com/actions/runner/blob/4f3a1023d8715cf4e18d94a16429ba99901182ac/src/Runner.Worker/StepsRunner.cs#L299-L313
/// [step-continue]: https://github.com/actions/runner/blob/4f3a1023d8715cf4e18d94a16429ba99901182ac/src/Runner.Worker/ExecutionContext.cs#L1424-L1441
fn field_reading(site: ExpressionSite) -> FieldReading {
    match site {
        ExpressionSite::WorkflowRunName
        | ExpressionSite::WorkflowConcurrency
        | ExpressionSite::WorkflowCallInputDefault
        | ExpressionSite::JobStrategy
        | ExpressionSite::JobRunsOn
        | ExpressionSite::JobTimeoutMinutes
        | ExpressionSite::JobCancelTimeoutMinutes
        | ExpressionSite::JobContinueOnError
        | ExpressionSite::JobDeploymentEnvironment
        | ExpressionSite::JobDeploymentEnvironmentName
        | ExpressionSite::JobConcurrency
        | ExpressionSite::ReusableWorkflowCallInput
        | ExpressionSite::ReusableWorkflowCallSecret => FieldReading::AtRunStartup,
        ExpressionSite::WorkflowEnvironmentVariables
        | ExpressionSite::WorkflowCallOutputValue
        | ExpressionSite::JobName
        | ExpressionSite::JobCondition
        | ExpressionSite::JobContainer
        | ExpressionSite::JobContainerEnvironmentVariables
        | ExpressionSite::JobContainerCredentials
        | ExpressionSite::JobServices
        | ExpressionSite::JobServiceEnvironmentVariables
        | ExpressionSite::JobServiceCredentials
        | ExpressionSite::JobEnvironmentVariables
        | ExpressionSite::JobDeploymentEnvironmentUrl
        | ExpressionSite::JobOutputValue
        | ExpressionSite::JobDefaultsRun
        | ExpressionSite::JobSnapshotImageName
        | ExpressionSite::JobSnapshotCondition => FieldReading::ForTheJob,
        ExpressionSite::JobStepName
        | ExpressionSite::JobStepCondition
        | ExpressionSite::JobStepRunScript
        | ExpressionSite::JobStepWorkingDirectory
        | ExpressionSite::JobStepEnvironmentVariables
        | ExpressionSite::JobStepInputs
        | ExpressionSite::JobStepWaitTargets
        | ExpressionSite::JobStepCancelTarget
        | ExpressionSite::ActionInputDefault
        | ExpressionSite::ActionOutputValue
        | ExpressionSite::ContainerActionArgument
        | ExpressionSite::ContainerActionEnvironmentVariables
        | ExpressionSite::ActionLifecycleCondition
        | ExpressionSite::CompositeStepName
        | ExpressionSite::CompositeStepCondition
        | ExpressionSite::CompositeStepRunScript
        | ExpressionSite::CompositeStepWorkingDirectory
        | ExpressionSite::CompositeStepShell
        | ExpressionSite::CompositeStepEnvironmentVariables
        | ExpressionSite::CompositeStepInputs => FieldReading::ForTheStep,
        ExpressionSite::JobStepTimeoutMinutes => FieldReading::StepTimeoutTheRunnerIgnores,
        ExpressionSite::JobStepContinueOnError | ExpressionSite::CompositeStepContinueOnError => {
            FieldReading::StepContinueOnErrorTheRunnerIgnores
        }
    }
}

/// What is wrong with an expression result for the field it fills, and what the field needs.
struct WrongResult {
    problem: String,
    help: String,
}

impl WrongResult {
    fn of_type(field: &str, needed: &str, found: &ValueType) -> Self {
        Self {
            problem: format!("yields a value of type {found} for {field}"),
            help: format!("{field} needs {needed}"),
        }
    }
}

/// The template evaluator in the runner validates an expression result against the definition it
/// fills, and it rejects an unknown mapping key.
///
/// - the validation: [`TemplateEvaluator.cs`, line 335][template-evaluator-validate]
/// - an unknown mapping key: [`TemplateEvaluator.cs`, line 223][template-evaluator-unknown-key]
///
/// [template-evaluator-validate]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L335
/// [template-evaluator-unknown-key]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L223
fn check_result_type<'project>(
    subject: &ExpressionOccurrence<'project>,
    context: &RuleContext<'project, Expression>,
    report: &mut Reporter,
) {
    let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
        return;
    };
    if !analysis.problems.is_empty() {
        return;
    }
    if fills_a_default_shell_that_is_empty_in_a_matrix_combination(subject, context) {
        let reading = field_reading(subject.site);
        report.report_github_reading(
            &RESULT_TYPE_MISMATCH,
            subject.expression.delimited_span,
            reading.github_reading(),
            DiagnosticWording::stating(format!(
                "this ${{{{ }}}} yields an empty shell for a matrix combination, and {}",
                reading.consequence()
            ))
            .with_help("give the shell a text in every matrix combination"),
        );
        return;
    }
    let found = &analysis.value_type;
    if matches!(
        (subject.fills, found),
        (
            FilledValueDefinition::BooleanInputDefault | FilledValueDefinition::NumberInputDefault,
            ValueType::String,
        )
    ) {
        report.report(
            &INPUT_DEFAULT_RESULT_TYPE_MISMATCH,
            subject.expression.delimited_span,
            input_default_message(subject.fills),
        );
        return;
    }
    let wrong = match (subject.fills, found) {
        (
            FilledValueDefinition::Number,
            ValueType::String
            | ValueType::Boolean
            | ValueType::Null
            | ValueType::Array(_)
            | ValueType::Object(_),
        ) => WrongResult::of_type(filled_field(subject.site), "a number", found),
        (
            FilledValueDefinition::Boolean,
            ValueType::String
            | ValueType::Number
            | ValueType::Null
            | ValueType::Array(_)
            | ValueType::Object(_),
        ) => WrongResult::of_type(filled_field(subject.site), "a boolean", found),
        (
            FilledValueDefinition::MappingOfStrings,
            ValueType::String
            | ValueType::Boolean
            | ValueType::Number
            | ValueType::Null
            | ValueType::Array(_),
        ) => WrongResult::of_type(filled_field(subject.site), "a mapping", found),
        (FilledValueDefinition::String { field }, ValueType::Array(_) | ValueType::Object(_)) => {
            WrongResult::of_type(field, "a string", found)
        }
        (
            FilledValueDefinition::StringOrObjectWithRequiredProperty { field, .. },
            ValueType::Array(_),
        ) => WrongResult::of_type(field, "a string or an object", found),
        (
            FilledValueDefinition::ObjectWithProperties { field, .. },
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Array(_),
        ) => WrongResult::of_type(field, "an object", found),
        (
            FilledValueDefinition::ListOfStrings { field },
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Object(_),
        ) => WrongResult::of_type(field, "an array of strings", found),
        (
            FilledValueDefinition::MatrixAxes,
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Array(_),
        ) => WrongResult::of_type("matrix", "an object of axes", found),
        (
            FilledValueDefinition::MatrixAxisValues,
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Object(_),
        ) => WrongResult::of_type("a matrix axis", "an array of values", found),
        (
            FilledValueDefinition::MatrixCombinations,
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Object(_),
        ) => WrongResult {
            problem: format!("yields a value of type {found} for matrix include or exclude"),
            help: "include and exclude need an array of objects".to_owned(),
        },
        (_, ValueType::Object(object)) if subject.site == ExpressionSite::JobRunsOn => {
            let Some(property) = object.properties().find(|property| {
                !RUNS_ON_MAPPING_KEYS
                    .iter()
                    .any(|key| key.eq_ignore_ascii_case(&property.spelling))
            }) else {
                return;
            };
            WrongResult {
                problem: format!(
                    "yields an object with the property \"{}\" for runs-on",
                    property.spelling
                ),
                help: "give runs-on an object with the keys \"group\" and \"labels\"".to_owned(),
            }
        }
        (
            FilledValueDefinition::UncheckedValue
            | FilledValueDefinition::Number
            | FilledValueDefinition::Boolean
            | FilledValueDefinition::String { .. }
            | FilledValueDefinition::MappingOfStrings
            | FilledValueDefinition::StringOrObjectWithRequiredProperty { .. }
            | FilledValueDefinition::ObjectWithProperties { .. }
            | FilledValueDefinition::ListOfStrings { .. }
            | FilledValueDefinition::MatrixAxes
            | FilledValueDefinition::MatrixAxisValues
            | FilledValueDefinition::MatrixCombinations
            | FilledValueDefinition::BooleanInputDefault
            | FilledValueDefinition::NumberInputDefault,
            _,
        ) => match evaluate_constant(&subject.expression.expression) {
            ConstantValue::Known(value) => match wrong_constant_value(subject.fills, &value) {
                Some(wrong) => wrong,
                None => return,
            },
            ConstantValue::DependsOnRuntime => return,
        },
    };
    let reading = field_reading(subject.site);
    report.report_github_reading(
        &RESULT_TYPE_MISMATCH,
        subject.expression.delimited_span,
        reading.github_reading(),
        DiagnosticWording::stating(format!(
            "this ${{{{ }}}} {}, and {}",
            wrong.problem,
            reading.consequence()
        ))
        .with_help(wrong.help),
    );
}

fn fills_a_default_shell_that_is_empty_in_a_matrix_combination<'project>(
    subject: &ExpressionOccurrence<'project>,
    context: &RuleContext<'project, Expression>,
) -> bool {
    let (ExpressionSite::JobDefaultsRun, ExpressionOwner::Job { job, .. }) =
        (subject.site, subject.owner)
    else {
        return false;
    };
    default_shell_that_the_matrix_of_the_job_leaves_empty(&context.matrix_of_job(job))
        .and_then(|shell| embedded_expressions(shell).first().copied())
        .is_some_and(|first| first.delimited_span == subject.expression.delimited_span)
}

/// The runner validates the keys and items of an evaluated object or array against the workflow
/// schema and fails the job on a mismatch.
///
/// - a key the definition does not list: [`TemplateEvaluator.cs`, line 223][unknown]
/// - a missing required property: [`TemplateEvaluator.cs`, line 267][required]
/// - an empty key where the definition asks for a non-empty string:
///   [`TemplateEvaluator.cs`, line 360][scalar]
/// - a mapping where the definition has none: [`TemplateEvaluator.cs`, line 139][mapping]
///
/// [unknown]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L223
/// [required]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L267
/// [scalar]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L360
/// [mapping]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L139
fn wrong_constant_value(
    fills: FilledValueDefinition,
    value: &RunnerExpressionValue,
) -> Option<WrongResult> {
    match (fills, value) {
        (FilledValueDefinition::MappingOfStrings, RunnerExpressionValue::Object(properties)) => {
            properties.contains_key("").then(|| WrongResult {
                problem: "yields an object with an empty property name for env".to_owned(),
                help: "give every variable a name".to_owned(),
            })
        }
        (
            FilledValueDefinition::StringOrObjectWithRequiredProperty {
                field,
                required_property,
            },
            RunnerExpressionValue::Object(properties),
        ) => (!properties
            .keys()
            .any(|key| key.eq_ignore_ascii_case(required_property)))
        .then(|| WrongResult {
            problem: format!(
                "yields an object without the property \"{required_property}\" for {field}"
            ),
            help: format!("add \"{required_property}\" to the object"),
        }),
        (
            FilledValueDefinition::ObjectWithProperties { field, properties },
            RunnerExpressionValue::Object(given),
        ) => {
            let unknown = given.keys().find(|key| {
                !properties
                    .iter()
                    .any(|property| property.eq_ignore_ascii_case(key))
            })?;
            let listed: Vec<String> = properties
                .iter()
                .map(|property| format!("\"{property}\""))
                .collect();
            Some(WrongResult {
                problem: format!("yields an object with the property \"{unknown}\" for {field}"),
                help: format!("give {field} only the properties {}", listed.join(" and ")),
            })
        }
        (FilledValueDefinition::MatrixCombinations, RunnerExpressionValue::Array(items)) => {
            let (index, item) = items
                .iter()
                .enumerate()
                .find(|(_, item)| !matches!(item, RunnerExpressionValue::Object(_)))?;
            Some(WrongResult {
                problem: format!(
                    "yields an array whose item {index} is a {} for matrix include or exclude",
                    ValueType::of_json_value(item)
                ),
                help: "give each item of include and exclude as an object of axis values"
                    .to_owned(),
            })
        }
        (
            FilledValueDefinition::UncheckedValue
            | FilledValueDefinition::Number
            | FilledValueDefinition::Boolean
            | FilledValueDefinition::String { .. }
            | FilledValueDefinition::MappingOfStrings
            | FilledValueDefinition::StringOrObjectWithRequiredProperty { .. }
            | FilledValueDefinition::ObjectWithProperties { .. }
            | FilledValueDefinition::ListOfStrings { .. }
            | FilledValueDefinition::MatrixAxes
            | FilledValueDefinition::MatrixAxisValues
            | FilledValueDefinition::MatrixCombinations
            | FilledValueDefinition::BooleanInputDefault
            | FilledValueDefinition::NumberInputDefault,
            _,
        ) => None,
    }
}

fn filled_field(site: ExpressionSite) -> &'static str {
    let path = site_description(site);
    path.rsplit('.').next().unwrap_or(path)
}

/// GitHub fails the calling run before any job for a boolean input whose default expression,
/// such as `default: ${{ inputs.text }}`, gives a string.
fn input_default_message(fills: FilledValueDefinition) -> DiagnosticWording {
    let input_type = if fills == FilledValueDefinition::BooleanInputDefault {
        "boolean"
    } else {
        "number"
    };
    DiagnosticWording::stating(format!(
        "the default of a {input_type} input yields a value of type string here, and GitHub fails the run that calls this workflow"
    ))
}
