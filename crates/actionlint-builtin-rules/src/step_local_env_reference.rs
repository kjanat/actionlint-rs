use actionlint_diagnostic::{DiagnosticWording, Location, Severity};
use actionlint_expression_syntax::{Expression as ExpressionNode, ExpressionKind};
use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
use actionlint_project_model::{ProjectDocument, steps_in_sequence};
use actionlint_rule_api::{
    Expression, ExpressionSettings, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata,
};
use actionlint_semantic_facts::{
    ExpressionOccurrence, ExpressionOwner, RunnerPlatform, StepPosition, StepSite,
};
use actionlint_source_text::Span;
use actionlint_workflow_model::{
    Defaults, EnvironmentVariables, Step, StepExecution, StepSequenceOwner, Templated,
    TemplatedMappingEntry,
};

use crate::expression_rule_support::{evaluated_subexpressions, source_span};

pub struct StepLocalEnvReference;

pub const ENV_DECLARED_ONLY_BY_AN_EARLIER_STEP: RuleCode = RuleCode {
    name: "env-declared-only-by-an-earlier-step",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

/// Text that may export a variable to later steps: the markers of `mentionsExport` and a read of
/// `github.env`.
///
/// - the markers: [`step_local_environment.go`, line 191][markers]
/// - the `github.env` read: [`step_local_environment.go`, line 222][github-env]
///
/// [markers]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/step_local_environment.go#L191
/// [github-env]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/step_local_environment.go#L222
const EXPORT_MARKERS: [&str; 5] = [
    "github_env",
    "set-env",
    "exportvariable",
    "github.env",
    "github[",
];

impl Rule for StepLocalEnvReference {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "step-local-env-reference",
        description: "Report env references to a variable that only the env of an earlier step declares",
        codes: &[&ENV_DECLARED_ONLY_BY_AN_EARLIER_STEP],
        code_families: &[],
    };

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
        let Some(scope) = EarlierStepEnvironment::of(&site, settings.runner.platform) else {
            return;
        };
        for node in evaluated_subexpressions(&subject.expression.expression) {
            let Some(name) = environment_reference(node) else {
                continue;
            };
            let Some(declaration) = scope.earlier_declaration(name) else {
                continue;
            };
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

struct EnvironmentDeclaration<'project> {
    name: &'project str,
    span: Span,
}

struct EarlierStepEnvironment<'project> {
    shared_and_own: Vec<&'project str>,
    action_inputs: Vec<&'project str>,
    earlier: Vec<EnvironmentDeclaration<'project>>,
    platform: RunnerPlatform,
}

impl<'project> EarlierStepEnvironment<'project> {
    fn of(site: &StepSite<'project>, platform: RunnerPlatform) -> Option<Self> {
        let StepSequenceOwner::Job { workflow, job } = site.owner else {
            return None;
        };
        let actionlint_workflow_model::JobKind::StepRunning(step_running) = &job.kind else {
            return None;
        };
        let document = site.document;
        let mut shared_and_own = Vec::new();
        for environment in [
            workflow.environment_variables.as_ref(),
            step_running.environment_variables.as_ref(),
            step_environment(site.step),
        ] {
            shared_and_own.extend(complete_names(environment)?);
            if mentions_export(document, environment.map(Templated::span)) {
                return None;
            }
        }
        for defaults in [workflow.defaults.as_ref(), step_running.defaults.as_ref()] {
            if mentions_export(document, defaults.map(|defaults: &Defaults| defaults.span)) {
                return None;
            }
        }
        let earlier_items = match site.position {
            StepPosition::Sequential { earlier } => earlier,
            StepPosition::InsideParallelGroup { earlier_than_group } => earlier_than_group,
        };
        let mut action_inputs = Vec::new();
        let mut earlier: Vec<EnvironmentDeclaration<'project>> = Vec::new();
        for step in steps_in_sequence(earlier_items) {
            if mentions_export(document, Some(step.span)) {
                return None;
            }
            if let StepExecution::UsesAction(uses) = &step.execution {
                match &uses.inputs {
                    Some(Templated::Literal(inputs)) => {
                        for entry in &inputs.value.entries {
                            match entry {
                                TemplatedMappingEntry::Named { name, .. } => {
                                    action_inputs.push(name.value.as_str());
                                }
                                TemplatedMappingEntry::ComputedName { .. }
                                | TemplatedMappingEntry::Inserted { .. } => return None,
                            }
                        }
                    }
                    Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                        return None;
                    }
                    None => {}
                }
            }
            if let Some(Templated::Literal(environment)) = step_environment(step) {
                for entry in &environment.value.entries {
                    if let TemplatedMappingEntry::Named { name, value } = entry
                        && !earlier.iter().any(|known| known.name == name.value)
                    {
                        earlier.push(EnvironmentDeclaration {
                            name: &name.value,
                            span: name.span.cover(value.span()),
                        });
                    }
                }
            }
        }
        if earlier.is_empty() {
            return None;
        }
        Some(Self {
            shared_and_own,
            action_inputs,
            earlier,
            platform,
        })
    }

    fn earlier_declaration(&self, reference: &str) -> Option<&EnvironmentDeclaration<'project>> {
        let always_names = |declared: &str| {
            declared == reference
                || (self.platform == RunnerPlatform::Windows
                    && equals_ordinal_ignore_case(declared, reference))
        };
        if self.shared_and_own.iter().any(|name| always_names(name))
            || self
                .action_inputs
                .iter()
                .any(|input| equals_ordinal_ignore_case(input, reference))
        {
            return None;
        }
        let may_name = |declared: &str| {
            declared == reference
                || (self.platform != RunnerPlatform::MacOsOrLinux
                    && equals_ordinal_ignore_case(declared, reference))
        };
        self.earlier
            .iter()
            .find(|declaration| declaration.name == reference)
            .or_else(|| {
                self.earlier
                    .iter()
                    .find(|declaration| may_name(declaration.name))
            })
    }
}

fn step_environment(step: &Step) -> Option<&Templated<EnvironmentVariables>> {
    match &step.execution {
        StepExecution::RunScript(run) => run.environment_variables.as_ref(),
        StepExecution::UsesAction(uses) => uses.environment_variables.as_ref(),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => None,
    }
}

fn complete_names(environment: Option<&Templated<EnvironmentVariables>>) -> Option<Vec<&str>> {
    let Some(environment) = environment else {
        return Some(Vec::new());
    };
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

fn mentions_export(document: &ProjectDocument, span: Option<Span>) -> bool {
    let Some(text) = span.and_then(|span| document.source().slice(span)) else {
        return false;
    };
    let lower = text.to_ascii_lowercase();
    EXPORT_MARKERS.iter().any(|marker| lower.contains(marker))
}
