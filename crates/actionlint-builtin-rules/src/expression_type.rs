use actionlint_diagnostic::Severity;
use actionlint_expression_semantics::{
    BuiltinFunction, ExpressionProblemKind, ExpressionSite, ParameterType, ValueType,
};
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_semantic_facts::{ExpressionMeaning, ExpressionOccurrence, FilledValueDefinition};

use crate::context_availability::site_description;
use crate::expression_rule_support::{analyzed_problems, source_span};

pub struct ExpressionType;

pub const ARGUMENT_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "argument-type",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const ARGUMENT_CONTENT_UNUSED: RuleCode = RuleCode {
    name: "argument-content-unused",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const OPERAND_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "operand-type",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const RESULT_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "result-type",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached,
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
        ],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        check_result_type(subject, report);
        for problem in analyzed_problems(subject) {
            let (code, message) = match &problem.kind {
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
                        ),
                    ),
                    ArgumentFailure::ContentUnused => (
                        &ARGUMENT_CONTENT_UNUSED,
                        format!(
                            "argument {argument_position} of {}() should be {} but has type {found}; the runner accepts it, and the result does not depend on its content",
                            function.canonical_name(),
                            parameter_description(*expected)
                        ),
                    ),
                },
                ExpressionProblemKind::PropertyAccessOnNonObject { property, found } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "property \"{property}\" is read from a value of type {found}, which has no properties, so the result is always null"
                    ),
                ),
                ExpressionProblemKind::PropertyFilterOnNonObjectElements { property, element } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "property \"{property}\" is read from filtered elements of type {element}, which have no properties"
                    ),
                ),
                ExpressionProblemKind::IndexAccessOnNonCollection { found } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "a value of type {found} is indexed, but only arrays and objects have elements, so the result is always null"
                    ),
                ),
                ExpressionProblemKind::CompositeIndex { found } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "an index of type {found} selects no element, so the result is always null"
                    ),
                ),
                ExpressionProblemKind::ObjectFilterOnPrimitive { found } => (
                    &OPERAND_TYPE_MISMATCH,
                    format!(
                        "the object filter \".*\" applies to arrays and objects, but this value has type {found}"
                    ),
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

// Contains, StartsWith and EndsWith return false, Join skips an object and a composite separator, and Format writes the kind name for a composite format string, at upstream/actions-runner src/Sdk/DTExpressions2/Expressions2/Sdk/Functions; Case throws at Case.cs:29 and FromJson parses the kind name at FromJson.cs:16.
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

// The template evaluator validates an expression result against the definition it fills at upstream/actions-runner src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs:335, and it rejects an unknown mapping key at :223.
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
        (_, ValueType::Object(object)) if subject.site == ExpressionSite::JobRunsOn => {
            let Some(property) = object.properties().find(|property| {
                !RUNS_ON_MAPPING_KEYS
                    .iter()
                    .any(|key| key.eq_ignore_ascii_case(&property.spelling))
            }) else {
                return;
            };
            format!(
                "runs-on reads the keys \"group\" and \"labels\" from an object, and this ${{{{ }}}} yields an object with the property \"{}\"; the runner rejects it when it evaluates runs-on",
                property.spelling
            )
        }
        (
            FilledValueDefinition::UncheckedValue
            | FilledValueDefinition::Number
            | FilledValueDefinition::Boolean
            | FilledValueDefinition::MappingOfStrings
            | FilledValueDefinition::BooleanInputDefault
            | FilledValueDefinition::NumberInputDefault,
            _,
        ) => return,
    };
    report.report(
        &RESULT_TYPE_MISMATCH,
        subject.expression.delimited_span,
        message,
    );
}

fn filled_field_message(site: ExpressionSite, needed: &str, found: &ValueType) -> String {
    let path = site_description(site);
    let field = path.rsplit('.').next().unwrap_or(path);
    format!(
        "{field} needs {needed}, and this ${{{{ }}}} yields a value of type {found}; the runner rejects it when it evaluates the value"
    )
}

// GitHub failed the calling run for a boolean input whose default expression yields a string in run 48098935433.
fn input_default_message(fills: FilledValueDefinition) -> String {
    let input_type = if fills == FilledValueDefinition::BooleanInputDefault {
        "boolean"
    } else {
        "number"
    };
    format!(
        "the default of a {input_type} input yields a value of type string here, and GitHub fails the run that calls this workflow"
    )
}
