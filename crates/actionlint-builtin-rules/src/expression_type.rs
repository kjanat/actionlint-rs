use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{
    BuiltinFunction, ConstantValue, ExpressionProblemKind, ExpressionSite, ParameterType,
    ValueType, evaluate_constant,
};
use actionlint_github_runner_compatibility::LooseJsonValue;
use actionlint_rule_api::{
    Expression, GithubRunEffect, ReportedTextTag, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, RunEffectEvidence,
};
use actionlint_semantic_facts::{ExpressionMeaning, ExpressionOccurrence, FilledValueDefinition};

use crate::context_availability::site_description;
use crate::expression_rule_support::{analyzed_problems, source_span};
use crate::{github_probe_runs, pinned_sources};

pub struct ExpressionType;

pub const ARGUMENT_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "argument-type",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const ARGUMENT_CONTENT_UNUSED: RuleCode = RuleCode {
    name: "argument-content-unused",
    default_severity: Severity::Warning,
    reported_text_tags: &[ReportedTextTag::UnusedOrIgnored],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const OPERAND_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "operand-type",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const RESULT_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "result-type",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs",
            360,
        ),
    ),
};

pub const INPUT_DEFAULT_RESULT_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "input-default-result-type",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::BOOLEAN_INPUT_DEFAULT_FROM_A_STRING_INPUT_PROBE],
        },
    ),
};

impl Rule for ExpressionType {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "expression-type",
        description: "Report expression operands and function arguments whose type makes the result meaningless or the evaluation fail",
        codes: &[
            &ARGUMENT_TYPE_MISMATCH,
            &ARGUMENT_CONTENT_UNUSED,
            &OPERAND_TYPE_MISMATCH,
            &RESULT_TYPE_MISMATCH,
            &INPUT_DEFAULT_RESULT_TYPE_MISMATCH,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        check_result_type(subject, report);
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
                    format!(
                        "property \"{property}\" is read from a value of type {found}, which has no properties, so the result is always null"
                    )
                    .into(),
                ),
                ExpressionProblemKind::PropertyFilterOnNonObjectElements { property, element } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "property \"{property}\" is read from filtered elements of type {element}, which have no properties"
                    )
                    .into(),
                ),
                ExpressionProblemKind::IndexAccessOnNonCollection { found } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "a value of type {found} is indexed, but only arrays and objects have elements, so the result is always null"
                    )
                    .into(),
                ),
                ExpressionProblemKind::CompositeIndex { found } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "an index of type {found} selects no element, so the result is always null"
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

/// The template evaluator in the runner validates an expression result against the definition it
/// fills, and it rejects an unknown mapping key.
///
/// - the validation: [`TemplateEvaluator.cs`, line 335][template-evaluator-validate]
/// - an unknown mapping key: [`TemplateEvaluator.cs`, line 223][template-evaluator-unknown-key]
///
/// [template-evaluator-validate]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L335
/// [template-evaluator-unknown-key]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L223
fn check_result_type(subject: &ExpressionOccurrence<'_>, report: &mut Reporter) {
    let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
        return;
    };
    if !analysis.problems.is_empty() {
        return;
    }
    let found = &analysis.value_type;
    let message = match (subject.fills, found) {
        (
            FilledValueDefinition::Number,
            ValueType::String
            | ValueType::Boolean
            | ValueType::Null
            | ValueType::Array(_)
            | ValueType::Object(_),
        ) => filled_field_message(subject.site, "a number", found),
        (
            FilledValueDefinition::Boolean,
            ValueType::String
            | ValueType::Number
            | ValueType::Null
            | ValueType::Array(_)
            | ValueType::Object(_),
        ) => filled_field_message(subject.site, "a boolean", found),
        (
            FilledValueDefinition::MappingOfStrings,
            ValueType::String
            | ValueType::Boolean
            | ValueType::Number
            | ValueType::Null
            | ValueType::Array(_),
        ) => filled_field_message(subject.site, "a mapping", found),
        (
            FilledValueDefinition::BooleanInputDefault | FilledValueDefinition::NumberInputDefault,
            ValueType::String,
        ) => input_default_message(subject.fills),
        (
            FilledValueDefinition::String { field },
            ValueType::Array(_) | ValueType::Object(_),
        ) => evaluated_field_message(field, "a string", found),
        (
            FilledValueDefinition::StringOrObjectWithRequiredProperty { field, .. },
            ValueType::Array(_),
        ) => evaluated_field_message(field, "a string or an object", found),
        (
            FilledValueDefinition::ObjectWithProperties { field, .. },
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Array(_),
        ) => evaluated_field_message(field, "an object", found),
        (
            FilledValueDefinition::ListOfStrings { field },
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Object(_),
        ) => evaluated_field_message(field, "an array of strings", found),
        (
            FilledValueDefinition::MatrixAxes,
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Array(_),
        ) => evaluated_field_message("matrix", "an object of axes", found),
        (
            FilledValueDefinition::MatrixAxisValues,
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Object(_),
        ) => evaluated_field_message("a matrix axis", "an array of values", found),
        (
            FilledValueDefinition::MatrixCombinations,
            ValueType::String | ValueType::Boolean | ValueType::Number | ValueType::Object(_),
        ) => DiagnosticWording::stating(format!(
            "this ${{{{ }}}} yields a value of type {found}, which the runner rejects when it evaluates matrix include or exclude"
        ))
        .with_help("include and exclude need an array of objects"),
        (_, ValueType::Object(object)) if subject.site == ExpressionSite::JobRunsOn => {
            let Some(property) = object.properties().find(|property| {
                !RUNS_ON_MAPPING_KEYS
                    .iter()
                    .any(|key| key.eq_ignore_ascii_case(&property.spelling))
            }) else {
                return;
            };
            DiagnosticWording::stating(format!(
                "this ${{{{ }}}} yields an object with the property \"{}\", which the runner rejects when it evaluates runs-on",
                property.spelling
            ))
            .with_help("give runs-on an object with the keys \"group\" and \"labels\"")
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
            ConstantValue::Known(value) => match constant_value_message(subject.fills, &value) {
                Some(message) => message,
                None => return,
            },
            ConstantValue::DependsOnRuntime => return,
        },
    };
    let code = match subject.fills {
        FilledValueDefinition::BooleanInputDefault | FilledValueDefinition::NumberInputDefault => {
            &INPUT_DEFAULT_RESULT_TYPE_MISMATCH
        }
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
        | FilledValueDefinition::MatrixCombinations => &RESULT_TYPE_MISMATCH,
    };
    report.report(code, subject.expression.delimited_span, message);
}

fn evaluated_field_message(field: &str, needed: &str, found: &ValueType) -> DiagnosticWording {
    DiagnosticWording::stating(format!(
        "this ${{{{ }}}} yields a value of type {found}, which the runner rejects when it evaluates {field}"
    ))
    .with_help(format!("{field} needs {needed}"))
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
fn constant_value_message(
    fills: FilledValueDefinition,
    value: &LooseJsonValue,
) -> Option<DiagnosticWording> {
    match (fills, value) {
        (FilledValueDefinition::MappingOfStrings, LooseJsonValue::Object(properties)) => {
            properties.contains_key("").then(|| {
                DiagnosticWording::stating(
                    "this ${{ }} yields an object with an empty property name, which the runner rejects when it evaluates env",
                )
                .with_help("give every variable a name")
            })
        }
        (
            FilledValueDefinition::StringOrObjectWithRequiredProperty {
                field,
                required_property,
            },
            LooseJsonValue::Object(properties),
        ) => (!properties
            .keys()
            .any(|key| key.eq_ignore_ascii_case(required_property)))
        .then(|| {
            DiagnosticWording::stating(format!(
                "this ${{{{ }}}} yields an object without the property \"{required_property}\", which the runner rejects when it evaluates {field}"
            ))
            .with_help(format!("add \"{required_property}\" to the object"))
        }),
        (
            FilledValueDefinition::ObjectWithProperties { field, properties },
            LooseJsonValue::Object(given),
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
            Some(
                DiagnosticWording::stating(format!(
                    "this ${{{{ }}}} yields an object with the property \"{unknown}\", which the runner rejects when it evaluates {field}"
                ))
                .with_help(format!(
                    "give {field} only the properties {}",
                    listed.join(" and ")
                )),
            )
        }
        (FilledValueDefinition::MatrixCombinations, LooseJsonValue::Array(items)) => {
            let (index, item) = items
                .iter()
                .enumerate()
                .find(|(_, item)| !matches!(item, LooseJsonValue::Object(_)))?;
            Some(
                DiagnosticWording::stating(format!(
                    "this ${{{{ }}}} yields an array whose item {index} is a {}, which the runner rejects when it evaluates matrix include or exclude",
                    ValueType::of_json_value(item)
                ))
                .with_help("give each item of include and exclude as an object of axis values"),
            )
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

fn filled_field_message(
    site: ExpressionSite,
    needed: &str,
    found: &ValueType,
) -> DiagnosticWording {
    let path = site_description(site);
    let field = path.rsplit('.').next().unwrap_or(path);
    DiagnosticWording::stating(format!(
        "this ${{{{ }}}} yields a value of type {found}, which the runner rejects when it evaluates {field}"
    ))
    .with_help(format!("{field} needs {needed}"))
}

/// GitHub fails the calling run for a boolean input whose default expression gives a string.
///
/// - `default: ${{ inputs.text }}`: the run failed before any job ran
///   ([probe file][boolean-input-default-from-a-string-input],
///   [run][boolean-input-default-from-a-string-input-run])
///
/// [boolean-input-default-from-a-string-input]: https://github.com/kjanat/actionlint-rs/blob/e5d324183b4376aea15bb68a6114701164723a64/.github/workflows/probe-boolean-input-default-from-a-string-input.yml
/// [boolean-input-default-from-a-string-input-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48098935433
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
