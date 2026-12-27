use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_project_model::RunnerProvider;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventTiming;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleFindingDecision;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicySets;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleRuleLevel;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerCandidate;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerHostingKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerOperatingSystemKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerSupportProblem;
use actionlint_project_model::runner_inventory_and_support_lifecycle::SupportState;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowService;
use actionlint_project_model::runner_inventory_and_support_lifecycle::assess_lifecycle_finding;
use actionlint_project_model::runner_inventory_and_support_lifecycle::builtin_runner_support_catalog;
use actionlint_project_model::runner_inventory_and_support_lifecycle::runner_support_problems;

use crate::lifecycle_report::lifecycle_report_of;
use crate::lifecycle_report::severity_of;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::RunsOn;
use actionlint_rule_analysis::subjects::RunsOnView;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::RunsOn as RunsOnDeclaration;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model_queries::RunnerHosting;
use actionlint_workflow_documents::model_queries::RunnerLabelsOfCombination;
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;
use actionlint_workflow_documents::model_queries::ScheduledJobRunner;
use actionlint_workflow_documents::model_queries::github_hosted_runner_architecture;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunnerSupport {
    pub repository_service: WorkflowService,
    pub lifecycle_policies: Vec<LifecyclePolicy>,
    pub enforced_lifecycle_policies: Vec<LifecyclePolicy>,
    pub level: LifecycleRuleLevel,
}

pub const RUNNER_DEPRECATED: RuleCode = RuleCode::new("deprecated", Severity::Warning);

pub const RUNNER_UNSUPPORTED: RuleCode = RuleCode::new("unsupported", Severity::Warning);

pub const RUNNER_SUPPORT_ENDS: RuleCode = RuleCode::new("support-ends", Severity::Warning);

pub const RUNNER_SUPPORT_STARTS: RuleCode = RuleCode::new("support-starts", Severity::Warning);

impl Rule for RunnerSupport {
    type Subject = RunsOn;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "runner-support",
        "Report runner selections whose support GitHub deprecated, ended or has not started on the assessment date",
        &[
            &RUNNER_DEPRECATED,
            &RUNNER_UNSUPPORTED,
            &RUNNER_SUPPORT_ENDS,
            &RUNNER_SUPPORT_STARTS,
        ],
    );

    /// Ported from `RunnerSupportChecks` of the Go implementation.
    ///
    /// - [`runner-support.go`, lines 28 to 84][go-rule]
    ///
    /// [go-rule]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/correctness/runner-support.go#L28-L84
    fn check<'project>(
        &self,
        subject: &RunsOnView<'project>,
        context: &RuleContext<'project, RunsOn>,
        report: &mut Reporter,
    ) {
        let project = context.project();
        let Some(as_of) = project.assessment_date() else {
            return;
        };
        let matrix = context.matrix_of_job(subject.job);
        let Some(runners) = matrix.scheduled_runners() else {
            return;
        };
        let provider = project.runner_provider();
        let catalog = match provider {
            RunnerProvider::GitHubRunnerLabels => builtin_runner_support_catalog(),
            RunnerProvider::RunnerInventory(inventory) => inventory.support_catalog(),
        };
        let span = support_span(subject.runs_on);
        let mut reported: Vec<(&'static str, String)> = Vec::new();
        for runner in runners {
            let candidates = candidates_of(runner, provider);
            for problem in
                runner_support_problems(&catalog, &candidates, &self.repository_service, as_of)
            {
                let decision = assess_lifecycle_finding(
                    &problem.proof,
                    LifecyclePolicySets {
                        project: &self.lifecycle_policies,
                        enforced: &self.enforced_lifecycle_policies,
                    },
                    self.level,
                );
                let policies = match decision {
                    LifecycleFindingDecision::Hidden => continue,
                    LifecycleFindingDecision::ReportedAtTheSeverityOfItsCode => None,
                    LifecycleFindingDecision::Reported {
                        severity, policies, ..
                    } => Some((severity_of(severity), policies)),
                };
                let code = code_of(&problem);
                let statement = statement_of(&problem);
                if reported
                    .iter()
                    .any(|(known_code, known)| *known_code == code.name && *known == statement)
                {
                    continue;
                }
                let wording = DiagnosticWording::stating(statement.clone())
                    .with_help(format!("see {}", problem.policy.url));
                match policies {
                    Some((severity, policies)) => report.report_with_lifecycle(
                        code,
                        span,
                        lifecycle_report_of(&problem.proof.event, &policies),
                        severity,
                        wording,
                    ),
                    None => report.report(code, span, wording),
                }
                reported.push((code.name, statement));
            }
        }
    }
}

fn support_span(runs_on: &Templated<RunsOnDeclaration>) -> Span {
    match runs_on {
        Templated::Literal(declaration) => match &declaration.value {
            RunsOnDeclaration::Labels(labels) => {
                labels.first().map_or(declaration.span, Templated::span)
            }
            RunsOnDeclaration::Group { group, labels } => match (labels, group) {
                (Some(Templated::Literal(labels)), _) if !labels.value.is_empty() => {
                    labels.value.first().map_or(labels.span, Templated::span)
                }
                (_, Some(group)) => group.span(),
                (Some(labels), None) => labels.span(),
                (None, None) => declaration.span,
            },
        },
        Templated::SingleExpression(_) | Templated::Interpolated(_) => runs_on.span(),
    }
}

fn candidates_of(
    runner: &ScheduledJobRunner<'_>,
    provider: &RunnerProvider,
) -> Vec<RunnerCandidate> {
    let RunnerLabelsOfCombination::Known {
        labels,
        runner_group,
    } = &runner.labels
    else {
        return Vec::new();
    };
    match provider {
        RunnerProvider::GitHubRunnerLabels => vec![label_candidate(runner, labels)],
        RunnerProvider::RunnerInventory(inventory) => {
            if !inventory.answers_runner_selections() {
                return Vec::new();
            }
            inventory
                .runners_carrying(labels, runner_group.as_deref())
                .into_iter()
                .map(|carrying| carrying.candidate())
                .collect()
        }
    }
}

/// The candidate follows the GitHub runner provider of the Go implementation, which reads the
/// hosting, the operating system and the architecture from the labels.
///
/// - [`provider.go`, lines 70 to 130][github-provider]
///
/// [github-provider]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/provider.go#L70-L130
fn label_candidate(runner: &ScheduledJobRunner<'_>, labels: &[String]) -> RunnerCandidate {
    let self_hosted = labels
        .iter()
        .any(|label| label.eq_ignore_ascii_case("self-hosted"));
    let hosting = if self_hosted {
        RunnerHostingKind::SelfHosted
    } else if runner.hosting() == RunnerHosting::GitHubHosted {
        RunnerHostingKind::Hosted
    } else {
        RunnerHostingKind::Unknown
    };
    let operating_system = match runner.operating_system() {
        RunnerOperatingSystem::Linux | RunnerOperatingSystem::LinuxWithoutDockerDaemon => {
            RunnerOperatingSystemKind::Linux
        }
        RunnerOperatingSystem::MacOs => RunnerOperatingSystemKind::MacOs,
        RunnerOperatingSystem::Windows => RunnerOperatingSystemKind::Windows,
        RunnerOperatingSystem::Undetermined => RunnerOperatingSystemKind::Unknown,
    };
    let mut architectures = labels.iter().filter_map(|label| {
        if self_hosted {
            match label.to_ascii_lowercase().as_str() {
                "arm" => Some("arm32"),
                "arm64" => Some("arm64"),
                "x64" => Some("x64"),
                _ => None,
            }
        } else {
            github_hosted_runner_architecture(label)
        }
    });
    let first = architectures.next();
    let architecture = match first {
        Some(first) if architectures.all(|other| other == first) => Some(first.to_owned()),
        Some(_) | None => None,
    };
    RunnerCandidate {
        hosting,
        operating_system,
        architecture,
    }
}

fn code_of(problem: &RunnerSupportProblem<'_>) -> &'static RuleCode {
    match (
        problem.proof.event.timing,
        problem.proof.event.kind,
        problem.state,
    ) {
        (LifecycleEventTiming::Upcoming, LifecycleEventKind::SupportStarts, _) => {
            &RUNNER_SUPPORT_STARTS
        }
        (
            LifecycleEventTiming::Upcoming,
            LifecycleEventKind::SupportEnds | LifecycleEventKind::RuntimeReplaced,
            _,
        ) => &RUNNER_SUPPORT_ENDS,
        (LifecycleEventTiming::InEffect, _, SupportState::Deprecated) => &RUNNER_DEPRECATED,
        (
            LifecycleEventTiming::InEffect,
            _,
            SupportState::Unsupported | SupportState::Supported | SupportState::Unknown,
        ) => &RUNNER_UNSUPPORTED,
    }
}

/// The statements follow `supportMessage` of the Go implementation.
///
/// - [`runner-support.go`, lines 62 to 84][support-message]
///
/// [support-message]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/correctness/runner-support.go#L62-L84
fn statement_of(problem: &RunnerSupportProblem<'_>) -> String {
    let description = &problem.policy.description;
    let effective = problem.proof.event.effective;
    match (
        problem.proof.event.timing,
        problem.proof.event.kind,
        effective,
    ) {
        (_, LifecycleEventKind::SupportStarts, Some(start)) => {
            format!("support for {description} is scheduled to start on {start}")
        }
        (LifecycleEventTiming::Upcoming, _, Some(end)) => {
            format!("support for {description} will end by {end}")
        }
        (LifecycleEventTiming::InEffect, _, Some(end))
            if problem.state == SupportState::Deprecated =>
        {
            format!("support for {description} is deprecated and will end by {end}")
        }
        (LifecycleEventTiming::InEffect, _, Some(end)) => {
            format!("support for {description} has ended as of {end}")
        }
        (_, _, None) if problem.state == SupportState::Deprecated => {
            format!("support for {description} is deprecated")
        }
        (_, _, None) => format!("{description} is not supported"),
    }
}
