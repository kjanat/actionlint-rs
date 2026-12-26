use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::runner_values::is_truthy;
use actionlint_github_actions_expressions::syntax::ComparisonOperator;
use actionlint_github_actions_expressions::syntax::Expression as ExpressionTree;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::LogicalOperator;
use actionlint_github_actions_expressions::type_inference::ExpressionAnalysis;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;

use crate::expression_rule_support::source_span;
use crate::expression_rule_support::subexpressions;
use crate::suspicious_expression_support::comparison_operator_spelling;
use crate::suspicious_expression_support::subexpression_type;
use crate::suspicious_expression_support::value_kind_name;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 85][coercion-disabled]
///
/// [coercion-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L85
pub struct Coercion;

pub const COMPARISON_RELIES_ON_COERCION: RuleCode =
    RuleCode::new("comparison-relies-on-coercion", Severity::Warning);

pub const ARGUMENT_CONVERTED_TO_STRING: RuleCode =
    RuleCode::new("argument-converted-to-string", Severity::Warning);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EvaluationDemand {
    Required,
    Conditional,
    Skipped,
}

impl Rule for Coercion {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "coercion",
        "Report comparisons and string parameters that rely on the type coercion of \
                      expressions",
        &[
            &COMPARISON_RELIES_ON_COERCION,
            &ARGUMENT_CONVERTED_TO_STRING,
        ],
    )
    .disabled_until_the_configuration_enables_it();

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
            return;
        };
        let root = &subject.expression.expression;
        for expression in subexpressions(root) {
            let ExpressionKind::Comparison {
                operator,
                left,
                right,
            } = &expression.kind
            else {
                continue;
            };
            let left_type = subexpression_type(analysis, left);
            let right_type = subexpression_type(analysis, right);
            if comparison_relies_on_coercion(*operator, &left_type, &right_type) {
                report.report(
                    &COMPARISON_RELIES_ON_COERCION,
                    source_span(subject.expression, expression.span),
                    DiagnosticWording::stating(format!(
                        "GitHub converts the values before it checks {} {} {}",
                        value_kind_name(&left_type),
                        comparison_operator_spelling(*operator),
                        value_kind_name(&right_type)
                    )),
                );
            }
        }
        let mut calls = Vec::new();
        collect_calls(root, EvaluationDemand::Required, &mut calls);
        for (function, arguments, demand) in calls {
            if !function.default_argument_counts().accepts(arguments.len()) {
                continue;
            }
            for (index, argument) in arguments.iter().enumerate() {
                if !takes_string_parameter(function, index, arguments, analysis) {
                    continue;
                }
                let argument_type = subexpression_type(analysis, argument);
                if !matches!(argument_type, ValueType::Boolean | ValueType::Null) {
                    continue;
                }
                let operation =
                    match demand.max(argument_demand(function, index, arguments, analysis)) {
                        EvaluationDemand::Required => "converts",
                        EvaluationDemand::Conditional => "may convert",
                        EvaluationDemand::Skipped => continue,
                    };
                report.report(
                    &ARGUMENT_CONVERTED_TO_STRING,
                    source_span(subject.expression, argument.span),
                    DiagnosticWording::stating(format!(
                        "{}() {operation} its {} argument from {} to a string",
                        function.canonical_name(),
                        ordinal(index + 1),
                        value_kind_name(&argument_type)
                    ))
                    .with_help("pass a string, or test the value directly"),
                );
            }
        }
    }
}

fn comparison_relies_on_coercion(
    operator: ComparisonOperator,
    left: &ValueType,
    right: &ValueType,
) -> bool {
    let composite =
        |value_type: &ValueType| matches!(value_type, ValueType::Array(_) | ValueType::Object(_));
    let kind = |value_type: &ValueType| value_kind_name(value_type);
    if matches!(left, ValueType::Any) || matches!(right, ValueType::Any) {
        return false;
    }
    match operator {
        ComparisonOperator::Equal | ComparisonOperator::NotEqual => {
            kind(left) != kind(right)
                && !matches!(left, ValueType::Null)
                && !matches!(right, ValueType::Null)
                && (composite(left) || composite(right))
        }
        ComparisonOperator::Less
        | ComparisonOperator::LessOrEqual
        | ComparisonOperator::Greater
        | ComparisonOperator::GreaterOrEqual => [left, right].into_iter().any(|operand| {
            composite(operand) || matches!(operand, ValueType::Null | ValueType::Boolean)
        }),
    }
}

type CallSite<'tree> = (BuiltinFunction, &'tree [ExpressionTree], EvaluationDemand);

fn collect_calls<'tree>(
    expression: &'tree ExpressionTree,
    demand: EvaluationDemand,
    calls: &mut Vec<CallSite<'tree>>,
) {
    match &expression.kind {
        ExpressionKind::LogicalChain { operator, operands } => {
            let deciding = matches!(operator, LogicalOperator::Or);
            let mut operand_demand = demand;
            for operand in operands {
                collect_calls(operand, operand_demand, calls);
                let decided = match evaluate_constant(operand) {
                    ConstantValue::Known(value) if is_truthy(&value) == deciding => {
                        EvaluationDemand::Skipped
                    }
                    ConstantValue::Known(_) => operand_demand,
                    ConstantValue::DependsOnRuntime => {
                        operand_demand.max(EvaluationDemand::Conditional)
                    }
                };
                operand_demand = operand_demand.max(decided);
            }
        }
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => {
            if let Some(builtin) = BuiltinFunction::from_spelling(&function.spelling) {
                calls.push((builtin, arguments, demand));
            }
            for argument in arguments {
                collect_calls(argument, demand, calls);
            }
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => {
            for child in expression.children() {
                collect_calls(child, demand, calls);
            }
        }
    }
}

fn takes_string_parameter(
    function: BuiltinFunction,
    index: usize,
    arguments: &[ExpressionTree],
    analysis: &ExpressionAnalysis,
) -> bool {
    let first_is_array = || {
        arguments
            .first()
            .is_some_and(|first| matches!(subexpression_type(analysis, first), ValueType::Array(_)))
    };
    match function {
        BuiltinFunction::StartsWith | BuiltinFunction::EndsWith | BuiltinFunction::HashFiles => {
            true
        }
        BuiltinFunction::Contains => !first_is_array(),
        BuiltinFunction::Join => index == 1 || !first_is_array(),
        BuiltinFunction::Format | BuiltinFunction::FromJson => index == 0,
        BuiltinFunction::Case
        | BuiltinFunction::ToJson
        | BuiltinFunction::Success
        | BuiltinFunction::Always
        | BuiltinFunction::Cancelled
        | BuiltinFunction::Failure => false,
    }
}

fn argument_demand(
    function: BuiltinFunction,
    index: usize,
    arguments: &[ExpressionTree],
    analysis: &ExpressionAnalysis,
) -> EvaluationDemand {
    let Some(first) = arguments.first() else {
        return EvaluationDemand::Required;
    };
    if index == 0 {
        return EvaluationDemand::Required;
    }
    let constant = evaluate_constant(first);
    match function {
        BuiltinFunction::StartsWith | BuiltinFunction::EndsWith | BuiltinFunction::Contains => {
            let contains = matches!(function, BuiltinFunction::Contains);
            match constant {
                ConstantValue::Known(RunnerExpressionValue::Object(_)) => EvaluationDemand::Skipped,
                ConstantValue::Known(RunnerExpressionValue::Array(items))
                    if contains && !items.is_empty() =>
                {
                    EvaluationDemand::Required
                }
                ConstantValue::Known(RunnerExpressionValue::Array(_)) => EvaluationDemand::Skipped,
                ConstantValue::Known(
                    RunnerExpressionValue::Null
                    | RunnerExpressionValue::Boolean(_)
                    | RunnerExpressionValue::Number(_)
                    | RunnerExpressionValue::String(_),
                ) => EvaluationDemand::Required,
                ConstantValue::DependsOnRuntime => match subexpression_type(analysis, first) {
                    ValueType::Any => EvaluationDemand::Conditional,
                    ValueType::Null
                    | ValueType::Boolean
                    | ValueType::Number
                    | ValueType::String => EvaluationDemand::Required,
                    ValueType::Object(_) => EvaluationDemand::Skipped,
                    ValueType::Array(_) if contains => EvaluationDemand::Conditional,
                    ValueType::Array(_) => EvaluationDemand::Skipped,
                },
            }
        }
        BuiltinFunction::Join => match constant {
            ConstantValue::Known(RunnerExpressionValue::Array(items)) if items.len() >= 2 => {
                EvaluationDemand::Required
            }
            ConstantValue::Known(_) => EvaluationDemand::Skipped,
            ConstantValue::DependsOnRuntime => EvaluationDemand::Conditional,
        },
        BuiltinFunction::Case
        | BuiltinFunction::Format
        | BuiltinFunction::ToJson
        | BuiltinFunction::FromJson
        | BuiltinFunction::HashFiles
        | BuiltinFunction::Success
        | BuiltinFunction::Always
        | BuiltinFunction::Cancelled
        | BuiltinFunction::Failure => EvaluationDemand::Required,
    }
}

fn ordinal(position: usize) -> String {
    const WORDS: [&str; 10] = [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth",
    ];
    if let Some(word) = position.checked_sub(1).and_then(|index| WORDS.get(index)) {
        return (*word).to_owned();
    }
    let suffix = match (position % 10, position % 100) {
        (1, hundredth) if hundredth != 11 => "st",
        (2, hundredth) if hundredth != 12 => "nd",
        (3, hundredth) if hundredth != 13 => "rd",
        _ => "th",
    };
    format!("{position}{suffix}")
}
