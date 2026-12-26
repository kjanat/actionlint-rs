use actionlint_diagnostic::DiagnosticWording;
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_problems::ExpressionProblemKind;
use actionlint_github_actions_expressions::syntax::Expression as SyntaxExpression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::type_inference::ExpressionAnalysis;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::StepSite;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::TriggerConfiguration;
use actionlint_workflow_documents::model::Workflow;

use crate::expression_rule_support::quoted_list;
use crate::expression_rule_support::source_span;
use crate::expression_rule_support::subexpressions;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RepositoryNames {
    #[default]
    Undeclared,
    Declared(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepositoryNameKind {
    ConfigurationVariable,
    Secret,
}

pub(crate) enum RepositoryNameCheck {
    Checked(Vec<UnlistedRepositoryName>),
    UnlistedNamesInADeploymentEnvironmentJob,
}

pub(crate) struct UnlistedRepositoryName {
    pub(crate) kind: RepositoryNameKind,
    pub(crate) source_span: Span,
    pub(crate) wording: DiagnosticWording,
}

pub(crate) fn unlisted_repository_names(
    occurrence: &ExpressionOccurrence<'_>,
    analysis: &ExpressionAnalysis,
    variables: &RepositoryNames,
    secrets: &RepositoryNames,
) -> RepositoryNameCheck {
    let declared_secrets = workflow_call_secret_names(occurrence.owner);
    let unlisted = subexpressions(&occurrence.expression.expression)
        .into_iter()
        .filter_map(|expression| {
            let RepositoryNameRead {
                receiver,
                name,
                name_span,
            } = repository_name_read(expression)?;
            let ExpressionKind::ContextAccess(context) = &receiver.kind else {
                return None;
            };
            let (kind, listed) = match ContextName::from_spelling(&context.spelling)? {
                ContextName::Vars => (RepositoryNameKind::ConfigurationVariable, variables),
                ContextName::Secrets => (RepositoryNameKind::Secret, secrets),
                ContextName::Github
                | ContextName::Env
                | ContextName::Inputs
                | ContextName::Needs
                | ContextName::Strategy
                | ContextName::Matrix
                | ContextName::Steps
                | ContextName::Job
                | ContextName::Jobs
                | ContextName::Runner => return None,
            };
            let RepositoryNames::Declared(listed) = listed else {
                return None;
            };
            if is_unavailable_here(analysis, context.span)
                || is_a_known_property(analysis, receiver, name)
                || contains_name(listed, name)
                || (kind == RepositoryNameKind::Secret && contains_name(&declared_secrets, name))
            {
                return None;
            }
            Some(UnlistedRepositoryName {
                kind,
                source_span: source_span(occurrence.expression, name_span),
                wording: unlisted_name_wording(kind, name, listed),
            })
        })
        .collect::<Vec<_>>();
    if !unlisted.is_empty() && job_selects_a_deployment_environment(occurrence.owner) {
        return RepositoryNameCheck::UnlistedNamesInADeploymentEnvironmentJob;
    }
    RepositoryNameCheck::Checked(unlisted)
}

struct RepositoryNameRead<'expression> {
    receiver: &'expression SyntaxExpression,
    name: &'expression str,
    name_span: Span,
}

fn repository_name_read(expression: &SyntaxExpression) -> Option<RepositoryNameRead<'_>> {
    match &expression.kind {
        ExpressionKind::PropertyDereference { receiver, property } => Some(RepositoryNameRead {
            receiver,
            name: property.spelling.as_str(),
            name_span: property.span,
        }),
        ExpressionKind::IndexAccess { operand, index } => match &index.kind {
            ExpressionKind::StringLiteral(name) => Some(RepositoryNameRead {
                receiver: operand,
                name: name.as_str(),
                name_span: index.span,
            }),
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
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn is_a_known_property(
    analysis: &ExpressionAnalysis,
    receiver: &SyntaxExpression,
    name: &str,
) -> bool {
    match analysis.type_of_subexpression(receiver) {
        Some(ValueType::Object(object)) => object.property(name).is_some(),
        Some(
            ValueType::Any
            | ValueType::Null
            | ValueType::Boolean
            | ValueType::Number
            | ValueType::String
            | ValueType::Array(_),
        )
        | None => false,
    }
}

fn is_unavailable_here(analysis: &ExpressionAnalysis, context: Span) -> bool {
    analysis.problems.iter().any(|problem| {
        problem.span == context
            && matches!(
                problem.kind,
                ExpressionProblemKind::ContextNotAvailable { .. }
            )
    })
}

fn contains_name(names: &[String], name: &str) -> bool {
    let name = name.to_lowercase();
    names.iter().any(|listed| listed.to_lowercase() == name)
}

/// A job with a deployment environment also reads the names of that environment, and without
/// known environments the Go implementation checks no name in that job.
///
/// - [`repository_names.go`, lines 55 and 56][environment-names]
///
/// [environment-names]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/repository_names.go#L55-L56
fn job_selects_a_deployment_environment(owner: ExpressionOwner<'_>) -> bool {
    match owner {
        ExpressionOwner::Job { job, .. }
        | ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::Job { job, .. },
            ..
        }) => match &job.kind {
            JobKind::StepRunning(job) => job.deployment_environment.is_some(),
            JobKind::ReusableWorkflowCall(_) => false,
        },
        ExpressionOwner::Workflow { .. }
        | ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::CompositeAction { .. },
            ..
        })
        | ExpressionOwner::ActionManifest { .. } => false,
    }
}

fn workflow_call_secret_names(owner: ExpressionOwner<'_>) -> Vec<String> {
    let workflow: Option<&Workflow> = match owner {
        ExpressionOwner::Workflow { workflow }
        | ExpressionOwner::Job { workflow, .. }
        | ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::Job { workflow, .. },
            ..
        }) => Some(workflow),
        ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::CompositeAction { .. },
            ..
        })
        | ExpressionOwner::ActionManifest { .. } => None,
    };
    workflow
        .into_iter()
        .flat_map(|workflow| &workflow.triggers)
        .flat_map(|triggers| &triggers.triggers)
        .filter_map(|trigger| match &trigger.configuration {
            TriggerConfiguration::WorkflowCall(call) => Some(call),
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Webhook(_)
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowDispatch(_)
            | TriggerConfiguration::RepositoryDispatch(_) => None,
        })
        .flat_map(|call| {
            call.secrets
                .iter()
                .flat_map(|section| &section.declarations)
        })
        .map(|secret| secret.name.value.clone())
        .collect()
}

fn unlisted_name_wording(
    kind: RepositoryNameKind,
    name: &str,
    listed: &[String],
) -> DiagnosticWording {
    let (noun, setting, nothing) = match kind {
        RepositoryNameKind::ConfigurationVariable => (
            "configuration variable",
            "repository.variables",
            "no variable",
        ),
        RepositoryNameKind::Secret => ("secret", "repository.secrets", "no secret"),
    };
    if listed.is_empty() {
        return DiagnosticWording::stating(format!(
            "{noun} \"{name}\" is not in {setting}, which lists {nothing}"
        ))
        .with_help(format!("add {name} to {setting} in the configuration file"));
    }
    let mut sorted: Vec<&str> = listed.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    DiagnosticWording::stating(format!(
        "{noun} \"{name}\" is not in {setting}, which lists {}",
        quoted_list(sorted)
    ))
    .with_help(format!(
        "fix the name, or add {name} to {setting} in the configuration file"
    ))
}
