use std::cell::LazyCell;

use actionlint_diagnostic::{DiagnosticWording, Location, Severity};
use actionlint_github_actions_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_github_actions_expressions::syntax::{Expression as ExpressionNode, ExpressionKind};
use actionlint_project_model::StepSite;
use actionlint_project_model::typed_expressions::{ExpressionOccurrence, ExpressionOwner};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::{
    EarlierStepEnvironments, Expression, ExpressionSettings, StepEnvironmentVariable,
    StepsBeforeAnExpression, text_may_export_variables,
};
use actionlint_workflow_documents::model::{
    EnvironmentVariables, JobKind, StepSequenceOwner, Templated, TemplatedMappingEntry,
};
use actionlint_workflow_documents::model_queries::RunnerPlatform;

use crate::expression_rule_support::{evaluated_subexpressions, source_span};

pub struct StepLocalEnvReference;

pub const ENV_DECLARED_ONLY_BY_AN_EARLIER_STEP: RuleCode =
    RuleCode::new("env-declared-only-by-an-earlier-step", Severity::Warning);

impl Rule for StepLocalEnvReference {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "step-local-env-reference",
        "Report env references to a variable that only the env of an earlier step declares",
        &[&ENV_DECLARED_ONLY_BY_AN_EARLIER_STEP],
    );

    /// The runner gives each step its own env on top of the job env, and names compare without
    /// case on Windows only.
    ///
    /// - [`StepsRunner.cs`, lines 101 to 105][step-env]
    ///
    /// [step-env]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/StepsRunner.cs#L101-L105
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        let ExpressionOwner::Step(site) = subject.owner else {
            return;
        };
        let ExpressionSettings::InsideStep(settings) = context.inherited() else {
            return;
        };
        let StepsBeforeAnExpression::EarlierStepsOfTheJob(earlier) = context.preceding() else {
            return;
        };
        let platform = settings.runner.platform;
        let around_the_step = LazyCell::new(|| VariablesAroundAStep::of(&site));
        for node in evaluated_subexpressions(&subject.expression.expression) {
            let Some(name) = environment_reference(node) else {
                continue;
            };
            let Some(declaration) = variable_of_an_earlier_step(&earlier, name, platform) else {
                continue;
            };
            if around_the_step.may_declare(name, platform) {
                continue;
            }
            let span = source_span(subject.expression, node.span);
            let reference = site.document.source().slice(span).unwrap_or(name);
            let declaration_location = Location {
                source: site.document.source().id(),
                span: declaration.span,
            };
            report.report_with_related_locations(
                &ENV_DECLARED_ONLY_BY_AN_EARLIER_STEP,
                span,
                &[declaration_location],
                DiagnosticWording::stating(format!(
                    "\"{}\" is declared only in the env of an earlier step, and the runner keeps it to that step, so {reference} is empty here",
                    declaration.name
                ))
                .with_help(format!(
                    "declare {} in the job or workflow env, or write it to GITHUB_ENV in the earlier step",
                    declaration.name
                )),
            );
        }
    }
}

fn environment_reference(node: &ExpressionNode) -> Option<&str> {
    let (receiver, name) = match &node.kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            (receiver, property.spelling.as_str())
        }
        ExpressionKind::IndexAccess { operand, index } => match &index.kind {
            ExpressionKind::StringLiteral(name) => (operand, name.as_str()),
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
            | ExpressionKind::MissingAfterSyntaxError => return None,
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
        | ExpressionKind::MissingAfterSyntaxError => return None,
    };
    match &receiver.kind {
        ExpressionKind::ContextAccess(context) if context.spelling.eq_ignore_ascii_case("env") => {
            Some(name)
        }
        ExpressionKind::ContextAccess(_)
        | ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

/// The variable of an earlier step that the reference names, when no earlier step may set a
/// variable with that name for the later steps.
fn variable_of_an_earlier_step<'project>(
    earlier: &EarlierStepEnvironments<'project>,
    reference: &str,
    platform: RunnerPlatform,
) -> Option<StepEnvironmentVariable<'project>> {
    let variable = earlier.variable(reference).or_else(|| {
        (platform != RunnerPlatform::MacOsOrLinux)
            .then(|| earlier.variable_ignoring_case(reference))
            .flatten()
    })?;
    let set_for_later_steps =
        earlier.may_set_unlisted_variables() || earlier.passes_action_input(reference);
    (!set_for_later_steps).then_some(variable)
}

/// The variables that the `env` of the workflow, the job and the step itself declare.
enum VariablesAroundAStep<'project> {
    Listed(Vec<&'project str>),
    /// The file leaves some of the names open, or the `env` or `defaults` may export more.
    NotAllListed,
}

impl<'project> VariablesAroundAStep<'project> {
    fn of(site: &StepSite<'project>) -> Self {
        let StepSequenceOwner::Job { workflow, job } = site.owner else {
            return Self::NotAllListed;
        };
        let JobKind::StepRunning(step_running) = &job.kind else {
            return Self::NotAllListed;
        };
        let environments = [
            workflow.environment_variables.as_ref(),
            step_running.environment_variables.as_ref(),
            site.step.environment_variables(),
        ];
        let defaults = [workflow.defaults.as_ref(), step_running.defaults.as_ref()];
        let mut spans = environments
            .into_iter()
            .flatten()
            .map(Templated::span)
            .chain(defaults.into_iter().flatten().map(|defaults| defaults.span));
        if spans.any(|span| text_may_export_variables(site.document, span)) {
            return Self::NotAllListed;
        }
        environments
            .into_iter()
            .flatten()
            .map(listed_names)
            .collect::<Option<Vec<_>>>()
            .map_or(Self::NotAllListed, |names| Self::Listed(names.concat()))
    }

    fn may_declare(&self, reference: &str, platform: RunnerPlatform) -> bool {
        match self {
            Self::Listed(names) => names.iter().any(|name| {
                *name == reference
                    || (platform == RunnerPlatform::Windows
                        && equals_ordinal_ignore_case(name, reference))
            }),
            Self::NotAllListed => true,
        }
    }
}

fn listed_names(environment: &Templated<EnvironmentVariables>) -> Option<Vec<&str>> {
    let Templated::Literal(environment) = environment else {
        return None;
    };
    environment
        .value
        .entries
        .iter()
        .map(|entry| match entry {
            TemplatedMappingEntry::Named { name, .. } => Some(name.value.as_str()),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        })
        .collect()
}
