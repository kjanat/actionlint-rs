use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::syntax::Expression as ExpressionNode;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::EarlierStepEnvironments;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_rule_analysis::subjects::ExpressionSettings;
use actionlint_rule_analysis::subjects::StepEnvironmentVariable;
use actionlint_rule_analysis::subjects::StepsBeforeAnExpression;
use actionlint_workflow_documents::model_queries::RunnerPlatform;

use crate::expression_rule_support::evaluated_subexpressions;
use crate::expression_rule_support::source_span;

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
        for node in evaluated_subexpressions(&subject.expression.expression) {
            let Some(name) = environment_reference(node) else {
                continue;
            };
            let Some(declaration) = variable_of_an_earlier_step(&earlier, name, platform) else {
                continue;
            };
            if earlier.may_be_declared_around_the_step(site.step, name, platform) {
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
                    "{reference} is empty here, \"{}\" is set only on an earlier step",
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
