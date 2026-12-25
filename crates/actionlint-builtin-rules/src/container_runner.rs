use actionlint_diagnostic::{GithubRejection, Severity};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::{
    ContainerOrService, ContainerOrServiceView, ContainerRole,
};
use actionlint_workflow_documents::model::{Container, Templated};
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;

pub struct ContainerRunner;

pub const CONTAINER_ON_RUNNER_WITHOUT_LINUX: RuleCode =
    RuleCode::new("container-on-runner-without-linux", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const CONTAINER_ON_RUNNER_WITHOUT_DOCKER_DAEMON: RuleCode =
    RuleCode::new("container-on-runner-without-docker-daemon", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

/// GitHub runs a job with `container: ''` or a null `container` without a container.
fn runs_without_a_container(subject: &ContainerOrServiceView<'_>) -> bool {
    matches!(subject.role, ContainerRole::JobContainer)
        && matches!(
            subject.container,
            Templated::Literal(container)
                if matches!(&container.value, Container::Image(image) if image.is_empty())
        )
}

impl Rule for ContainerRunner {
    type Subject = ContainerOrService;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "container-runner",
        "Require a Linux runner with a Docker daemon for job and service containers",
        &[
            &CONTAINER_ON_RUNNER_WITHOUT_LINUX,
            &CONTAINER_ON_RUNNER_WITHOUT_DOCKER_DAEMON,
        ],
    );

    fn check<'project>(
        &self,
        subject: &ContainerOrServiceView<'project>,
        context: &RuleContext<'project, ContainerOrService>,
        report: &mut Reporter,
    ) {
        if runs_without_a_container(subject) {
            return;
        }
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
