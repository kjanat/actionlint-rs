use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{ExpressionProblemKind, ExpressionSite};
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence,
};
use actionlint_semantic_facts::ExpressionOccurrence;

use crate::expression_rule_support::{analyzed_problems, context_list, quoted_list, source_span};
use crate::github_probe_runs;

pub struct ContextAvailability;

pub const CONTEXT_NOT_AVAILABLE: RuleCode = RuleCode {
    name: "unavailable-context",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::UNAVAILABLE_CONTEXT_PROBE],
        },
    ),
};

pub const FUNCTION_NOT_AVAILABLE: RuleCode = RuleCode {
    name: "unavailable-function",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::UNAVAILABLE_FUNCTION_PROBE],
        },
    ),
};

impl Rule for ContextAvailability {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "context-availability",
        description: "Report contexts and functions that GitHub does not provide where the expression occurs",
        codes: &[&CONTEXT_NOT_AVAILABLE, &FUNCTION_NOT_AVAILABLE],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        let place = site_description(subject.site);
        for problem in analyzed_problems(subject) {
            let (code, message) = match &problem.kind {
                ExpressionProblemKind::ContextNotAvailable {
                    spelling,
                    available,
                    ..
                } => (
                    &CONTEXT_NOT_AVAILABLE,
                    DiagnosticWording::stating(format!(
                        "context \"{spelling}\" is not available in {place}"
                    ))
                    .with_help(if available.is_empty() {
                        "no context is available there".to_owned()
                    } else {
                        format!("the available contexts are {}", context_list(available))
                    }),
                ),
                ExpressionProblemKind::SpecialFunctionNotAvailable { spelling, function } => {
                    let allowed: Vec<&str> = ExpressionSite::ALL
                        .into_iter()
                        .filter(|site| site.availability().special_function(*function).is_some())
                        .map(site_description)
                        .collect();
                    (
                        &FUNCTION_NOT_AVAILABLE,
                        DiagnosticWording::stating(format!(
                            "function \"{spelling}\" is not available in {place}"
                        ))
                        .with_help(format!("it is available in {}", quoted_list(allowed))),
                    )
                }
                ExpressionProblemKind::UnknownContext { .. }
                | ExpressionProblemKind::UnknownProperty { .. }
                | ExpressionProblemKind::UndocumentedProperty { .. }
                | ExpressionProblemKind::UnknownFunction { .. }
                | ExpressionProblemKind::InvalidConfigurationVariableName { .. }
                | ExpressionProblemKind::FunctionNameWithoutCall { .. }
                | ExpressionProblemKind::WrongArgumentCount { .. }
                | ExpressionProblemKind::EvenArgumentCountForCase { .. }
                | ExpressionProblemKind::FormatPlaceholderWithoutArgument { .. }
                | ExpressionProblemKind::InvalidFormatString { .. }
                | ExpressionProblemKind::FormatArgumentNotReferenced { .. }
                | ExpressionProblemKind::UnsupportedFormatSpecifier { .. }
                | ExpressionProblemKind::InvalidJsonArgument { .. }
                | ExpressionProblemKind::JsonMemberCollision { .. }
                | ExpressionProblemKind::LenientJsonArgument
                | ExpressionProblemKind::ArgumentTypeMismatch { .. }
                | ExpressionProblemKind::PropertyAccessOnNonObject { .. }
                | ExpressionProblemKind::PropertyFilterOnNonObjectElements { .. }
                | ExpressionProblemKind::IndexAccessOnNonCollection { .. }
                | ExpressionProblemKind::CompositeIndex { .. }
                | ExpressionProblemKind::ObjectFilterOnPrimitive { .. } => continue,
            };
            report.report(code, source_span(subject.expression, problem.span), message);
        }
    }
}

pub(crate) fn site_description(site: ExpressionSite) -> &'static str {
    match site {
        ExpressionSite::WorkflowRunName => "run-name",
        ExpressionSite::WorkflowEnvironmentVariables => "env",
        ExpressionSite::WorkflowConcurrency => "concurrency",
        ExpressionSite::WorkflowCallInputDefault => "on.workflow_call.inputs.<input_id>.default",
        ExpressionSite::WorkflowCallOutputValue => "on.workflow_call.outputs.<output_id>.value",
        ExpressionSite::JobName => "jobs.<job_id>.name",
        ExpressionSite::JobCondition => "jobs.<job_id>.if",
        ExpressionSite::JobStrategy => "jobs.<job_id>.strategy",
        ExpressionSite::JobRunsOn => "jobs.<job_id>.runs-on",
        ExpressionSite::JobTimeoutMinutes => "jobs.<job_id>.timeout-minutes",
        ExpressionSite::JobCancelTimeoutMinutes => "jobs.<job_id>.cancel-timeout-minutes",
        ExpressionSite::JobContinueOnError => "jobs.<job_id>.continue-on-error",
        ExpressionSite::JobContainer => "jobs.<job_id>.container",
        ExpressionSite::JobContainerEnvironmentVariables => "jobs.<job_id>.container.env",
        ExpressionSite::JobContainerCredentials => "jobs.<job_id>.container.credentials",
        ExpressionSite::JobServices => "jobs.<job_id>.services",
        ExpressionSite::JobServiceEnvironmentVariables => "jobs.<job_id>.services.<service_id>.env",
        ExpressionSite::JobServiceCredentials => "jobs.<job_id>.services.<service_id>.credentials",
        ExpressionSite::JobEnvironmentVariables => "jobs.<job_id>.env",
        ExpressionSite::JobDeploymentEnvironment => "jobs.<job_id>.environment",
        ExpressionSite::JobDeploymentEnvironmentName => "jobs.<job_id>.environment.name",
        ExpressionSite::JobDeploymentEnvironmentUrl => "jobs.<job_id>.environment.url",
        ExpressionSite::JobConcurrency => "jobs.<job_id>.concurrency",
        ExpressionSite::JobOutputValue => "jobs.<job_id>.outputs",
        ExpressionSite::JobDefaultsRun => "jobs.<job_id>.defaults.run",
        ExpressionSite::JobSnapshotCondition => "jobs.<job_id>.snapshot.if",
        ExpressionSite::ReusableWorkflowCallInput => "jobs.<job_id>.with",
        ExpressionSite::ReusableWorkflowCallSecret => "jobs.<job_id>.secrets",
        ExpressionSite::JobStepName => "jobs.<job_id>.steps.name",
        ExpressionSite::JobStepCondition => "jobs.<job_id>.steps.if",
        ExpressionSite::JobStepContinueOnError => "jobs.<job_id>.steps.continue-on-error",
        ExpressionSite::JobStepTimeoutMinutes => "jobs.<job_id>.steps.timeout-minutes",
        ExpressionSite::JobStepRunScript => "jobs.<job_id>.steps.run",
        ExpressionSite::JobStepWorkingDirectory => "jobs.<job_id>.steps.working-directory",
        ExpressionSite::JobStepEnvironmentVariables => "jobs.<job_id>.steps.env",
        ExpressionSite::JobStepInputs => "jobs.<job_id>.steps.with",
        ExpressionSite::JobStepWaitTargets => "jobs.<job_id>.steps.wait",
        ExpressionSite::JobStepCancelTarget => "jobs.<job_id>.steps.cancel",
        ExpressionSite::ActionInputDefault => "inputs.<input_id>.default",
        ExpressionSite::ActionOutputValue => "outputs.<output_id>.value",
        ExpressionSite::ContainerActionArgument => "runs.args",
        ExpressionSite::ContainerActionEnvironmentVariables => "runs.env",
        ExpressionSite::ActionLifecycleCondition => "runs.pre-if and runs.post-if",
        ExpressionSite::CompositeStepName => "runs.steps.name",
        ExpressionSite::CompositeStepCondition => "runs.steps.if",
        ExpressionSite::CompositeStepContinueOnError => "runs.steps.continue-on-error",
        ExpressionSite::CompositeStepRunScript => "runs.steps.run",
        ExpressionSite::CompositeStepWorkingDirectory => "runs.steps.working-directory",
        ExpressionSite::CompositeStepShell => "runs.steps.shell",
        ExpressionSite::CompositeStepEnvironmentVariables => "runs.steps.env",
        ExpressionSite::CompositeStepInputs => "runs.steps.with",
    }
}
