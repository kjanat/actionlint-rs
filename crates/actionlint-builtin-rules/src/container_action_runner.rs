use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::Project;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::UsesStep;
use actionlint_rule_analysis::subjects::UsesStepView;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::UsesReference;
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;
use actionlint_workflow_documents::model_queries::StaticCondition;
use actionlint_workflow_documents::model_queries::static_condition;

pub struct ContainerActionRunner;

pub const CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX: RuleCode =
    RuleCode::new("container-action-on-runner-without-linux", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

/// The runner pulls or builds the image of a Docker container action in a step of its own before
/// the first step of the job, so the step guards of the action do not apply.
///
/// - [`ActionManager.cs`, lines 136 to 146][action-manager]
///
/// [action-manager]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManager.cs#L136-L146
pub const CONTAINER_ACTION_ON_RUNNER_WITHOUT_DOCKER_DAEMON: RuleCode = RuleCode::new(
    "container-action-on-runner-without-docker-daemon",
    Severity::Error,
)
.rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

impl Rule for ContainerActionRunner {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "container-action-runner",
        "Require a Linux runner with a Docker daemon for Docker container actions",
        &[
            &CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX,
            &CONTAINER_ACTION_ON_RUNNER_WITHOUT_DOCKER_DAEMON,
        ],
    );

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let runs_in_a_container = match (&subject.uses.reference, context.callee()) {
            (UsesReference::ContainerImage { .. }, _) => true,
            (_, Resolution::Resolved(action)) => {
                action_runs_in_a_container(context.project(), action)
            }
            (
                _,
                Resolution::DependsOnCallerCheckout
                | Resolution::Unavailable(_)
                | Resolution::Unresolved,
            ) => false,
        };
        let guarded = !matches!(
            static_condition(subject.uses_step.condition.as_ref()),
            StaticCondition::Absent | StaticCondition::ConstantTrue
        );
        if !runs_in_a_container || guarded {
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
                format!("\"{}\" needs Linux, this job runs on macOS", uses.value),
            ),
            RunnerOperatingSystem::Windows => report.report(
                &CONTAINER_ACTION_ON_RUNNER_WITHOUT_LINUX,
                uses.span,
                format!("\"{}\" needs Linux, this job runs on Windows", uses.value),
            ),
            RunnerOperatingSystem::LinuxWithoutDockerDaemon => report.report(
                &CONTAINER_ACTION_ON_RUNNER_WITHOUT_DOCKER_DAEMON,
                uses.span,
                format!(
                    "\"{}\" needs a running Docker daemon, ubuntu-slim has none",
                    uses.value
                ),
            ),
            RunnerOperatingSystem::Linux | RunnerOperatingSystem::Undetermined => {}
        }
    }
}

fn action_runs_in_a_container(project: &Project, action: &Action) -> bool {
    match &action.declaration {
        ActionDeclaration::DockerfileWithoutManifest { .. }
        | ActionDeclaration::ContainerImageInUses { .. } => true,
        ActionDeclaration::ManifestFile { .. } => project
            .manifest_of_action(action)
            .and_then(|manifest| manifest.runs.as_ref())
            .is_some_and(|runs| matches!(runs.execution, ActionExecution::Container(_))),
    }
}
