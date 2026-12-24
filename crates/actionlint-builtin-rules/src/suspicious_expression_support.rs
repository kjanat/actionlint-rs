use actionlint_github_actions_expressions::constant_evaluation::{
    ConstantValue, evaluate_constant,
};
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::syntax::{
    ComparisonOperator, Expression, ExpressionKind,
};
use actionlint_github_actions_expressions::type_inference::ExpressionAnalysis;
use actionlint_github_actions_expressions::value_types::ValueType;

pub(crate) fn ungrouped(expression: &Expression) -> &Expression {
    match &expression.kind {
        ExpressionKind::Grouping { inner } => ungrouped(inner),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::MissingAfterSyntaxError => expression,
    }
}

pub(crate) fn static_reference_path(expression: &Expression) -> Option<String> {
    match &ungrouped(expression).kind {
        ExpressionKind::ContextAccess(context) => Some(context.case_insensitive_name()),
        ExpressionKind::PropertyDereference { receiver, property } => Some(format!(
            "{}.{}",
            static_reference_path(receiver)?,
            property.case_insensitive_name()
        )),
        ExpressionKind::IndexAccess { operand, index } => match &ungrouped(index).kind {
            ExpressionKind::StringLiteral(key) => Some(format!(
                "{}.{}",
                static_reference_path(operand)?,
                key.to_ascii_lowercase()
            )),
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::ContextAccess(_)
            | ExpressionKind::PropertyDereference { .. }
            | ExpressionKind::IndexAccess { .. }
            | ExpressionKind::ObjectFilter { .. }
            | ExpressionKind::FunctionCall { .. }
            | ExpressionKind::LogicalNot { .. }
            | ExpressionKind::Comparison { .. }
            | ExpressionKind::LogicalChain { .. }
            | ExpressionKind::Grouping { .. }
            | ExpressionKind::MissingAfterSyntaxError => None,
        },
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

pub(crate) fn subexpression_type(
    analysis: &ExpressionAnalysis,
    expression: &Expression,
) -> ValueType {
    match analysis.type_of_subexpression(expression) {
        Some(ValueType::Any) | None => match evaluate_constant(expression) {
            ConstantValue::Known(value) => ValueType::of_json_value(&value),
            ConstantValue::DependsOnRuntime => ValueType::Any,
        },
        Some(known) => known.clone(),
    }
}

pub(crate) fn value_kind_name(value_type: &ValueType) -> &'static str {
    match value_type {
        ValueType::Any => "any",
        ValueType::Null => "null",
        ValueType::Boolean => "bool",
        ValueType::Number => "number",
        ValueType::String => "string",
        ValueType::Array(_) => "array",
        ValueType::Object(_) => "object",
    }
}

pub(crate) fn comparison_operator_spelling(operator: ComparisonOperator) -> &'static str {
    match operator {
        ComparisonOperator::Less => "<",
        ComparisonOperator::LessOrEqual => "<=",
        ComparisonOperator::Greater => ">",
        ComparisonOperator::GreaterOrEqual => ">=",
        ComparisonOperator::Equal => "==",
        ComparisonOperator::NotEqual => "!=",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConditionField {
    WorkflowCondition,
    CompositeStepCondition,
    OtherField,
}

pub(crate) fn condition_field(site: ExpressionSite) -> ConditionField {
    match site {
        ExpressionSite::JobCondition
        | ExpressionSite::JobStepCondition
        | ExpressionSite::JobSnapshotCondition => ConditionField::WorkflowCondition,
        ExpressionSite::CompositeStepCondition => ConditionField::CompositeStepCondition,
        ExpressionSite::WorkflowRunName
        | ExpressionSite::WorkflowEnvironmentVariables
        | ExpressionSite::WorkflowConcurrency
        | ExpressionSite::WorkflowCallInputDefault
        | ExpressionSite::WorkflowCallOutputValue
        | ExpressionSite::JobName
        | ExpressionSite::JobStrategy
        | ExpressionSite::JobRunsOn
        | ExpressionSite::JobTimeoutMinutes
        | ExpressionSite::JobCancelTimeoutMinutes
        | ExpressionSite::JobContinueOnError
        | ExpressionSite::JobContainer
        | ExpressionSite::JobContainerEnvironmentVariables
        | ExpressionSite::JobContainerCredentials
        | ExpressionSite::JobServices
        | ExpressionSite::JobServiceEnvironmentVariables
        | ExpressionSite::JobServiceCredentials
        | ExpressionSite::JobEnvironmentVariables
        | ExpressionSite::JobDeploymentEnvironment
        | ExpressionSite::JobDeploymentEnvironmentName
        | ExpressionSite::JobDeploymentEnvironmentUrl
        | ExpressionSite::JobConcurrency
        | ExpressionSite::JobOutputValue
        | ExpressionSite::JobDefaultsRun
        | ExpressionSite::JobSnapshotImageName
        | ExpressionSite::ReusableWorkflowCallInput
        | ExpressionSite::ReusableWorkflowCallSecret
        | ExpressionSite::JobStepName
        | ExpressionSite::JobStepContinueOnError
        | ExpressionSite::JobStepTimeoutMinutes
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
        | ExpressionSite::CompositeStepContinueOnError
        | ExpressionSite::CompositeStepRunScript
        | ExpressionSite::CompositeStepWorkingDirectory
        | ExpressionSite::CompositeStepShell
        | ExpressionSite::CompositeStepEnvironmentVariables
        | ExpressionSite::CompositeStepInputs => ConditionField::OtherField,
    }
}
