use crate::github_probe_runs;
use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    ContainerOrService, ContainerOrServiceView, ContainerRole, GithubRunEffect, Reporter, Rule,
    RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_semantic_facts::RunnerOperatingSystem;

pub struct ContainerRunner;

pub const CONTAINER_ON_RUNNER_WITHOUT_LINUX: RuleCode = RuleCode {
    name: "container-on-runner-without-linux",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::JOB_CONTAINER_ON_WINDOWS_PROBE,
                github_probe_runs::SERVICE_CONTAINER_ON_WINDOWS_PROBE,
                github_probe_runs::JOB_CONTAINER_ON_MACOS_PROBE,
            ],
        },
    ),
};

pub const CONTAINER_ON_RUNNER_WITHOUT_DOCKER_DAEMON: RuleCode = RuleCode {
    name: "container-on-runner-without-docker-daemon",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::INSERT_EXPRESSION_IN_JOB_CONTAINER_ENV_PROBE,
                github_probe_runs::JOB_CONTAINER_ON_UBUNTU_SLIM_PROBE,
                github_probe_runs::SERVICE_CONTAINER_ON_UBUNTU_SLIM_PROBE,
            ],
        },
    ),
};

impl Rule for ContainerRunner {
    type Subject = ContainerOrService;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "container-runner",
        description: "Require a Linux runner with a Docker daemon for job and service containers",
        codes: &[
            &CONTAINER_ON_RUNNER_WITHOUT_LINUX,
            &CONTAINER_ON_RUNNER_WITHOUT_DOCKER_DAEMON,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ContainerOrServiceView<'project>,
        context: &RuleContext<'project, ContainerOrService>,
        report: &mut Reporter,
    ) {
        let container = match subject.role {
            ContainerRole::JobContainer => "job container".to_owned(),
            ContainerRole::ServiceContainer { name } => {
                format!("service container \"{}\"", name.value)
            }
        };
        let span = match subject.role {
            ContainerRole::JobContainer => subject.container.span(),
            ContainerRole::ServiceContainer { name } => name.span,
        };
        // Container jobs need a Linux runner with Docker:
        // https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idcontainer
        match context.inherited() {
            RunnerOperatingSystem::MacOs => report.report(
                &CONTAINER_ON_RUNNER_WITHOUT_LINUX,
                span,
                format!("{container} needs a Linux runner, and runs-on selects a macOS runner"),
            ),
            RunnerOperatingSystem::Windows => report.report(
                &CONTAINER_ON_RUNNER_WITHOUT_LINUX,
                span,
                format!("{container} needs a Linux runner, and runs-on selects a Windows runner"),
            ),
            RunnerOperatingSystem::LinuxWithoutDockerDaemon => report.report(
                &CONTAINER_ON_RUNNER_WITHOUT_DOCKER_DAEMON,
                span,
                format!("{container} needs a Docker daemon, and the ubuntu-slim runner has no Docker daemon at /var/run/docker.sock"),
            ),
            RunnerOperatingSystem::Linux | RunnerOperatingSystem::Undetermined => {}
        }
    }
}
