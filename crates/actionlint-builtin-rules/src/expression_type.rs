use actionlint_diagnostic::Severity;
use actionlint_expression_semantics::{ExpressionProblemKind, ParameterType};
use actionlint_rule_api::{Expression, Reporter, Rule, RuleCode, RuleContext, RuleMetadata};
use actionlint_semantic_facts::ExpressionOccurrence;

use crate::expression_rule_support::{analyzed_problems, source_span};

pub struct ExpressionType;

pub const ARGUMENT_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "argument-type",
    default_severity: Severity::Error,
};

pub const OPERAND_TYPE_MISMATCH: RuleCode = RuleCode {
    name: "operand-type",
    default_severity: Severity::Error,
};

impl Rule for ExpressionType {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "expression-type",
        description: "Report expression operands and function arguments whose type makes the result meaningless or the evaluation fail",
        codes: &[&ARGUMENT_TYPE_MISMATCH, &OPERAND_TYPE_MISMATCH],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for problem in analyzed_problems(subject) {
            let (code, message) = match &problem.kind {
                ExpressionProblemKind::ArgumentTypeMismatch {
                    function,
                    argument_position,
                    expected,
                    found,
                } => (
                    &ARGUMENT_TYPE_MISMATCH,
                    format!(
                        "argument {argument_position} of {}() must be {} but has type {found}",
                        function.canonical_name(),
                        parameter_description(*expected)
                    ),
                ),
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
                | ExpressionProblemKind::JsonMemberCollision { .. } => continue,
            };
            report.report(code, source_span(subject.expression, problem.span), message);
        }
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
