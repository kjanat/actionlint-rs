use crate::github_probe_runs;
use actionlint_diagnostic::Severity;
use actionlint_project_model::{Action, ActionContract, ActionDeclaration, Project};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence, UsesStep, UsesStepView,
};
use actionlint_semantic_facts::{RunnerOperatingSystem, StaticCondition, static_condition};
use actionlint_workflow_model::{ActionExecution, UsesReference};

pub struct ContainerActionRunner;

pub const CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX: RuleCode = RuleCode {
    name: "container-action-on-runner-without-linux",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::DOCKER_STEP_ON_WINDOWS_PROBE,
                github_probe_runs::DOCKER_STEP_ON_MACOS_PROBE,
                github_probe_runs::DOCKER_ACTION_CALL_ON_WINDOWS_PROBE,
            ],
        },
    ),
};

pub const CONTAINER_ACTION_ON_RUNNER_WITHOUT_DOCKER_DAEMON: RuleCode = RuleCode {
    name: "container-action-on-runner-without-docker-daemon",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::DOCKER_ACTION_CALL_ON_UBUNTU_SLIM_PROBE],
        },
    ),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionKind {
    Container,
    OtherOrUndetermined,
}

impl Rule for ContainerActionRunner {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "container-action-runner",
        description: "Require a Linux runner with a Docker daemon for Docker container actions",
        codes: &[
            &CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX,
            &CONTAINER_ACTION_ON_RUNNER_WITHOUT_DOCKER_DAEMON,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let kind = match (&subject.uses.reference, context.callee()) {
            (UsesReference::ContainerImage { .. }, _) => ActionKind::Container,
            (_, Resolution::Resolved(action)) => kind_of_action(context.project(), action),
            (
                _,
                Resolution::DependsOnCallerCheckout
                | Resolution::Unavailable(_)
                | Resolution::Unresolved,
            ) => ActionKind::OtherOrUndetermined,
        };
        let guarded = !matches!(
            static_condition(subject.uses_step.condition.as_ref()),
            StaticCondition::Absent | StaticCondition::ConstantTrue
        );
        if kind != ActionKind::Container || guarded {
            return;
        }
        let uses = &subject.uses.text;
        // The runner throws "Container action is only supported on Linux".
        //
        // - [`ContainerActionHandler.cs`, line 36][container-action-only-on-linux]
        //
        // [container-action-only-on-linux]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ContainerActionHandler.cs#L36
        match context.inherited().operating_system {
            RunnerOperatingSystem::MacOs => report.report(
                &CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX,
                uses.span,
                format!(
                    "\"{}\" is a Docker container action, which runs only on Linux, and runs-on selects a macOS runner",
                    uses.value
                ),
            ),
            RunnerOperatingSystem::Windows => report.report(
                &CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX,
                uses.span,
                format!(
                    "\"{}\" is a Docker container action, which runs only on Linux, and runs-on selects a Windows runner",
                    uses.value
                ),
            ),
            RunnerOperatingSystem::LinuxWithoutDockerDaemon => report.report(
                &CONTAINER_ACTION_ON_RUNNER_WITHOUT_DOCKER_DAEMON,
                uses.span,
                format!(
                    "\"{}\" is a Docker container action, and the ubuntu-slim runner has no Docker daemon to pull and run its image",
                    uses.value
                ),
            ),
            RunnerOperatingSystem::Linux | RunnerOperatingSystem::Undetermined => {}
        }
    }
}

fn kind_of_action(project: &Project, action: &Action) -> ActionKind {
    match &action.declaration {
        ActionDeclaration::DockerfileWithoutManifest { .. }
        | ActionDeclaration::ContainerImageInUses { .. } => ActionKind::Container,
        ActionDeclaration::ManifestFile { .. } => match project.action_contract(action) {
            ActionContract::Declared { manifest } => {
                match manifest.runs.as_ref().map(|runs| &runs.execution) {
                    Some(ActionExecution::Container(_)) => ActionKind::Container,
                    Some(
                        ActionExecution::Composite(_)
                        | ActionExecution::JavaScript(_)
                        | ActionExecution::Plugin(_)
                        | ActionExecution::Undetermined,
                    )
                    | None => ActionKind::OtherOrUndetermined,
                }
            }
            ActionContract::Undeclared | ActionContract::ManifestUnavailable => {
                ActionKind::OtherOrUndetermined
            }
        },
    }
}
