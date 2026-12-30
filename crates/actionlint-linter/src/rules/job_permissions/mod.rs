mod action_permissions;
mod cli_permissions;
mod job_token_holders;
mod script_tokens;

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use crate::interface::RuleContext;
use crate::subjects::WorkflowFile;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::EffectiveWorkingDirectory;
use actionlint_semantic::EnvironmentSource;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::StepReference;
use actionlint_semantic::StepSequenceInvocation;
use actionlint_semantic::StepSite;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSiteId;
use actionlint_semantic::scripts::RunnerFileRecordsCompleteness;
use actionlint_semantic::scripts::ScriptReaderChoice;
use actionlint_semantic::scripts::ScriptReaderLanguage;
use actionlint_semantic::scripts::distinct_script_reader_choices;
use actionlint_semantic::scripts::read_shell_commands;
use actionlint_semantic::shells::CustomShells;
use actionlint_semantic::shells::ShellDialect;
use actionlint_semantic::shells::UncheckedScriptShell;
use actionlint_workflow::model::ActionExecution;
use actionlint_workflow::model::ActionHost;
use actionlint_workflow::model::ActionManifest;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::LiteralActionInput;
use actionlint_workflow::model::PermissionGrant;
use actionlint_workflow::model::PermissionScope;
use actionlint_workflow::model::ReusableWorkflowCallJob;
use actionlint_workflow::model::RunScriptStep;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepInputs;
use actionlint_workflow::model::StepRunningJob;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model::TemplatedMappingEntry;
use actionlint_workflow::model::TriggerEvent;
use actionlint_workflow::model::TriggerEventName;
use actionlint_workflow::model::UsesActionStep;
use actionlint_workflow::model::UsesReference;
use actionlint_workflow::model::UsesSpecification;
use actionlint_workflow::model::Workflow;
use actionlint_workflow::model::steps_in_sequence;
use actionlint_workflow::model_queries::StaticCondition;
use actionlint_workflow::model_queries::static_condition;

use crate::rules::job_permissions::action_permissions::PermissionCondition;
use crate::rules::job_permissions::action_permissions::PublishedActionPermissions;
use crate::rules::job_permissions::action_permissions::published_permissions_of;
use crate::rules::job_permissions::action_permissions::uses_token_only_for_public_downloads_or_never;
use crate::rules::job_permissions::job_token_holders::HeldValue;
use crate::rules::job_permissions::job_token_holders::JobTokenHolders;
use crate::rules::job_permissions::script_tokens::add_permissions_of_a_script;
use crate::rules::permission_levels::AccessRank;
use crate::rules::permission_levels::access_of;
use crate::rules::permission_levels::all_permission_scopes;

/// A part of a job that can use the job token for more than the file shows.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum UnboundedPart {
    Scripts,
    Containers,
    ActionOrCalledWorkflow(String),
}

/// Permissions required by the operations that the workflow exposes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct MinimumPermissions(BTreeMap<PermissionScope, AccessRank>);

impl MinimumPermissions {
    pub(crate) fn scopes(&self) -> &BTreeMap<PermissionScope, AccessRank> {
        &self.0
    }
}

/// Only a complete set can be written back as a permissions declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CompletePermissions<'a>(&'a MinimumPermissions);

impl<'a> CompletePermissions<'a> {
    pub(crate) const NONE: Self = Self(&EMPTY_PERMISSIONS);

    pub(crate) fn required(self) -> &'a MinimumPermissions {
        self.0
    }
}

static EMPTY_PERMISSIONS: MinimumPermissions = MinimumPermissions(BTreeMap::new());

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct JobTokenNeeds {
    minimum: MinimumPermissions,
    unbounded_parts: BTreeSet<UnboundedPart>,
}

impl JobTokenNeeds {
    pub(crate) fn complete(&self) -> Option<CompletePermissions<'_>> {
        self.unbounded_parts
            .is_empty()
            .then_some(CompletePermissions(&self.minimum))
    }

    pub(crate) fn minimum(&self) -> &MinimumPermissions {
        &self.minimum
    }

    pub(crate) fn unbounded_parts(&self) -> &BTreeSet<UnboundedPart> {
        &self.unbounded_parts
    }

    fn add(&mut self, scope: PermissionScope, access: AccessRank) {
        let known = self.minimum.0.entry(scope).or_insert(access);
        *known = access.max(*known);
    }

    /// Adds a permission that an action uses with this token under a condition. The condition is
    /// `None` when the file leaves it open.
    fn add_need_of_an_action(
        &mut self,
        uses: &UsesSpecification,
        (scope, access): (PermissionScope, AccessRank),
        token: HeldValue,
        condition: Option<bool>,
    ) {
        match (token, condition) {
            (HeldValue::Other | HeldValue::OwnRepository, _) | (_, Some(false)) => {}
            (HeldValue::JobToken, Some(true)) => self.add(scope, access),
            (HeldValue::JobToken | HeldValue::PossibleJobToken | HeldValue::Unknown, _) => {
                if self
                    .minimum
                    .0
                    .get(&scope)
                    .is_none_or(|known| *known < access)
                {
                    self.add_unknown_needs_of(uses);
                }
            }
        }
    }

    fn add_unknown_needs_of(&mut self, uses: &UsesSpecification) {
        let written = uses.text.value.as_str();
        let name = match &uses.reference {
            UsesReference::Repository(_) => written
                .rsplit_once('@')
                .map_or(written, |(name, _git_ref)| name),
            UsesReference::UnresolvableRepository(_)
            | UsesReference::Workspace { .. }
            | UsesReference::SelfRepository { .. }
            | UsesReference::ContainerImage { .. }
            | UsesReference::Unknown(_) => written,
        };
        self.unbounded_parts
            .insert(UnboundedPart::ActionOrCalledWorkflow(name.to_owned()));
    }
}

/// What `git` in the workspace uses to reach the remote repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GitCredentials {
    WithoutJobToken,
    JobTokenForOwnRepository,
    PossibleJobToken,
    Unknown,
}

impl GitCredentials {
    fn merge(self, other: Self) -> Self {
        if self == other {
            return self;
        }
        match (self, other) {
            (Self::WithoutJobToken | Self::Unknown, Self::WithoutJobToken | Self::Unknown) => {
                Self::Unknown
            }
            (Self::JobTokenForOwnRepository | Self::PossibleJobToken, _)
            | (_, Self::JobTokenForOwnRepository | Self::PossibleJobToken) => {
                Self::PossibleJobToken
            }
        }
    }
}

/// The credentials that a step leaves for the steps after it.
#[derive(Debug, Clone, Default)]
struct CredentialsOfAJob {
    /// `None` before the first checkout.
    git: Option<GitCredentials>,
    /// Without a repository in its options or variables, `gh` takes the default that
    /// `gh repo set-default` wrote, and then the first remote. A remote named `upstream` comes
    /// before `origin`.
    ///
    /// - [`context.go`, lines 70 to 86][default-and-first-remote]
    /// - [`remote.go`, lines 60 to 78][order-of-the-remotes]
    ///
    /// [default-and-first-remote]: https://github.com/cli/cli/blob/fdd9e7646b7b8ce1d77f738e412ffc608c2f0545/context/context.go#L70-L86
    /// [order-of-the-remotes]: https://github.com/cli/cli/blob/fdd9e7646b7b8ce1d77f738e412ffc608c2f0545/context/remote.go#L60-L78
    github_command_line_can_work_on_another_repository: bool,
    job_token_opens_the_github_container_registry: bool,
}

pub(crate) fn job_token_needs<'project>(
    context: &RuleContext<'project, WorkflowFile>,
    workflow: &'project Workflow,
    job: &'project Job,
) -> JobTokenNeeds {
    let document = context.scope().document;
    let mut reading = JobReading {
        project: context.project(),
        context,
        workflow_runs_on_pull_requests: runs_on_pull_requests(workflow),
        invocation_of_the_job: StepSequenceInvocation::of_job(workflow, job),
        credentials: CredentialsOfAJob::default(),
        composite_actions_around: Vec::new(),
        needs: JobTokenNeeds::default(),
    };
    match &job.kind {
        JobKind::StepRunning(step_running) => {
            let holders =
                JobTokenHolders::of_workflow(starts_from(workflow, &[TriggerEvent::WorkflowCall]))
                    .with_environment(workflow.environment_variables.as_ref())
                    .with_environment(step_running.environment_variables.as_ref());
            reading.read_containers(document, job, step_running, &holders);
            reading.read_steps(document, StepSequenceOwner::Job { workflow, job }, &holders);
        }
        JobKind::ReusableWorkflowCall(call) => reading.read_reusable_workflow_call(document, call),
    }
    reading.needs
}

/// `None` when only a caller of the workflow can decide it. A called workflow runs on the event of
/// its caller.
fn runs_on_pull_requests(workflow: &Workflow) -> Option<bool> {
    let events_of_pull_requests = [
        TriggerEvent::PullRequest,
        TriggerEvent::PullRequestReview,
        TriggerEvent::PullRequestReviewComment,
        TriggerEvent::PullRequestTarget,
    ];
    if starts_from(workflow, &events_of_pull_requests) {
        Some(true)
    } else if starts_from(workflow, &[TriggerEvent::WorkflowCall]) {
        None
    } else {
        Some(false)
    }
}

fn starts_from(workflow: &Workflow, events: &[TriggerEvent]) -> bool {
    workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .any(|trigger| {
            matches!(trigger.event.value, TriggerEventName::Known(event) if events.contains(&event))
        })
}

struct JobReading<'context, 'project> {
    project: &'project Project,
    context: &'context RuleContext<'project, WorkflowFile>,
    workflow_runs_on_pull_requests: Option<bool>,
    invocation_of_the_job: StepSequenceInvocation<'project>,
    credentials: CredentialsOfAJob,
    /// Outermost first.
    composite_actions_around: Vec<&'project ProjectDocument>,
    needs: JobTokenNeeds,
}

impl<'project> JobReading<'_, 'project> {
    /// GitHub fails the run at startup when a job of the called workflow declares more access than
    /// the caller grants.
    fn read_reusable_workflow_call(
        &mut self,
        document: &'project ProjectDocument,
        call: &'project ReusableWorkflowCallJob,
    ) {
        let Some(uses) = &call.uses else {
            return;
        };
        let resolution = self
            .project
            .uses_resolution(UsesSiteId::job(document.id(), uses));
        let called_workflow = match resolution {
            Some(UsesResolution::ReusableWorkflow(callee)) => self
                .project
                .document(callee)
                .and_then(ProjectDocument::workflow),
            Some(
                UsesResolution::Action(_)
                | UsesResolution::LocalWorkflowFileMissing
                | UsesResolution::DependsOnCallerCheckout,
            )
            | None => None,
        };
        let Some((called_workflow, jobs)) =
            called_workflow.and_then(|workflow| Some((workflow, workflow.jobs.as_ref()?)))
        else {
            self.needs.add_unknown_needs_of(uses);
            return;
        };
        for job in &jobs.jobs {
            let declared = job
                .permissions
                .as_ref()
                .or(called_workflow.permissions.as_ref())
                .filter(|declared| matches!(declared.grant, PermissionGrant::PerScope(_)));
            let Some(declared) = declared else {
                self.needs.add_unknown_needs_of(uses);
                continue;
            };
            for (scope, _) in all_permission_scopes() {
                let access = access_of(declared, scope);
                if access != AccessRank::NoAccess {
                    self.needs.add(scope, access);
                }
            }
        }
    }

    fn read_containers(
        &mut self,
        document: &ProjectDocument,
        job: &Job,
        step_running: &StepRunningJob,
        holders: &JobTokenHolders,
    ) {
        let container = step_running.container.as_ref().map(Templated::span);
        let services = step_running.services.as_ref().map(Templated::span);
        let can_get_the_job_token = container.into_iter().chain(services).any(|span| {
            let uses_an_alias = job
                .alias_uses
                .iter()
                .any(|site| span.contains_span(site.alias));
            uses_an_alias
                || document
                    .source()
                    .slice(span)
                    .is_none_or(|declaration| holders.text_can_hold_job_token(declaration))
        });
        if can_get_the_job_token {
            self.needs.unbounded_parts.insert(UnboundedPart::Containers);
        }
    }

    fn read_steps(
        &mut self,
        document: &'project ProjectDocument,
        owner: StepSequenceOwner<'project>,
        holders: &JobTokenHolders,
    ) {
        let steps = owner
            .step_sequence()
            .into_iter()
            .flat_map(|sequence| steps_in_sequence(sequence.items));
        for step in steps {
            let reference = StepReference {
                document: document.id(),
                step_span: step.span,
            };
            let Some(site) = self.context.graph().step_site(reference) else {
                continue;
            };
            let effects = self.context.graph().step_environments();
            let mut effective = holders.clone();
            for context in effects.at(reference) {
                for update in effects.sources(context, None).into_iter().rev() {
                    match update.source {
                        EnvironmentSource::Write(writer) => {
                            let Some(summary) = effects.effects(writer.reference()) else {
                                continue;
                            };
                            if summary.unread.is_some() {
                                effective.doubt_every_variable();
                            }
                            for script in &summary.scripts {
                                let records = &script.environment;
                                if records.completeness
                                    == RunnerFileRecordsCompleteness::TextUnknownUntilRunTimeFollows
                                {
                                    effective.doubt_every_variable();
                                }
                                for record in &records.records {
                                    effective.doubt_variable(&record.name);
                                }
                            }
                        }
                        EnvironmentSource::Step(caller) => {
                            effective =
                                effective.with_environment(caller.step.environment_variables())
                        }
                        EnvironmentSource::Workflow(..)
                        | EnvironmentSource::Job(..)
                        | EnvironmentSource::UnknownCaller(..) => {}
                    }
                }
            }
            let holders_of_the_step = effective.with_environment(step.environment_variables());
            let previous = self.credentials.clone();
            let condition = match &step.execution {
                StepExecution::RunScript(run) => {
                    let condition = static_condition(run.condition.as_ref());
                    if condition == StaticCondition::ConstantFalse {
                        continue;
                    }
                    self.read_run_step(site, run, holders_of_the_step);
                    condition
                }
                StepExecution::UsesAction(uses_step) => {
                    let condition = static_condition(uses_step.condition.as_ref());
                    if condition == StaticCondition::ConstantFalse {
                        continue;
                    }
                    self.read_uses_step(document, uses_step, &holders_of_the_step);
                    condition
                }
                StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => continue,
            };
            if condition == StaticCondition::DependsOnRuntime {
                let previous_git = previous.git.unwrap_or(GitCredentials::WithoutJobToken);
                self.credentials.git = self.credentials.git.map(|kept| previous_git.merge(kept));
                self.credentials
                    .job_token_opens_the_github_container_registry &=
                    previous.job_token_opens_the_github_container_registry;
            }
        }
    }

    fn read_run_step(
        &mut self,
        site: StepSite<'project>,
        run: &'project RunScriptStep,
        holders: JobTokenHolders,
    ) {
        self.needs.unbounded_parts.insert(UnboundedPart::Scripts);
        let Some(script) = &run.script_text else {
            return;
        };
        let shells = self
            .context
            .possible_shells_in_invocation(&site, &self.invocation_of_the_job);
        let commands = distinct_script_reader_choices(&shells, &CustomShells::default())
            .iter()
            .find_map(dialect_of_a_posix_shell)
            .and_then(|dialect| read_shell_commands(&script.text, dialect).ok());
        if let Some(commands) = commands {
            add_permissions_of_a_script(
                &script.text,
                &commands,
                site.effective_working_directory() == EffectiveWorkingDirectory::Workspace,
                holders,
                &mut self.credentials,
                &mut self.needs,
            );
        }
    }

    fn read_uses_step(
        &mut self,
        document: &'project ProjectDocument,
        uses_step: &'project UsesActionStep,
        holders: &JobTokenHolders,
    ) {
        let Some(uses) = &uses_step.uses else {
            return;
        };
        let inputs = GivenInputs {
            inputs: uses_step.inputs.as_ref(),
            holders,
        };
        let action = name_of_repository_action(uses).unwrap_or_default();
        if uses_token_only_for_public_downloads_or_never(&action) {
            return;
        }
        let published = published_permissions_of(&action);
        let has_a_reader_of_its_own =
            matches!(action.as_str(), "actions/checkout" | "docker/login-action");
        if (published.is_some() || has_a_reader_of_its_own) && !file_shows_every_name(inputs.inputs)
        {
            self.needs.add_unknown_needs_of(uses);
            if action == "actions/checkout" {
                self.credentials.git = Some(GitCredentials::PossibleJobToken);
                self.credentials
                    .github_command_line_can_work_on_another_repository = true;
            } else if action == "docker/login-action" {
                self.credentials
                    .job_token_opens_the_github_container_registry = false;
            }
        } else if let Some(published) = published {
            self.read_published_permissions(published, uses, &inputs);
        } else if action == "actions/checkout" {
            self.read_checkout(uses, &inputs);
        } else if action == "docker/login-action" {
            self.read_container_registry_login(uses, &inputs);
        } else {
            self.read_action_outside_table(document, uses, &inputs);
        }
    }

    /// - the permission: [`README.md`, lines 379 to 384][recommended-permissions]
    /// - the credentials that stay for `git`: [`README.md`, line 33][persisted-credentials]
    ///
    /// [recommended-permissions]: https://github.com/actions/checkout/blob/f548e57e544e1ff5a4c46bf1e1b8685f8e4a348a/README.md#L379-L384
    /// [persisted-credentials]: https://github.com/actions/checkout/blob/f548e57e544e1ff5a4c46bf1e1b8685f8e4a348a/README.md#L33
    fn read_checkout(&mut self, uses: &UsesSpecification, inputs: &GivenInputs<'_>) {
        let token = inputs.token_in("token");
        let is_the_own_repository = inputs.has_value("repository") == Some(false)
            || inputs.value_of("repository").is_some_and(|repository| {
                inputs.holders.value_of(repository) == HeldValue::OwnRepository
            });
        self.needs.add_need_of_an_action(
            uses,
            (PermissionScope::Contents, AccessRank::Read),
            token,
            is_the_own_repository.then_some(true),
        );
        self.credentials
            .github_command_line_can_work_on_another_repository |= !is_the_own_repository;
        let keeps_credentials = inputs.is_true("persist-credentials", true);
        let has_a_key = inputs.has_value("ssh-key");
        let kept = if !token.can_be_job_token()
            || keeps_credentials == Some(false)
            || has_a_key == Some(true)
        {
            GitCredentials::WithoutJobToken
        } else if (token, is_the_own_repository, keeps_credentials, has_a_key)
            == (HeldValue::JobToken, true, Some(true), Some(false))
        {
            GitCredentials::JobTokenForOwnRepository
        } else if token == HeldValue::Unknown {
            GitCredentials::Unknown
        } else {
            GitCredentials::PossibleJobToken
        };
        // A checkout in the workspace replaces its credentials. A separate path can
        // leave another checkout in use by later steps.
        self.credentials.git = Some(if inputs.has_value("path") == Some(false) {
            kept
        } else {
            self.credentials
                .git
                .map_or(kept, |earlier| earlier.merge(kept))
        });
    }

    /// Only a login with a password other than the job token is known to need no permission. The
    /// README names none for a login on `ghcr.io` with the job token.
    ///
    /// - [`README.md`, lines 62 to 66][open-id-connect]: `id-token: write` without a password
    /// - [`README.md`, lines 94 to 115][login]: the job token as the password of `ghcr.io`
    ///
    /// [open-id-connect]: https://github.com/docker/login-action/blob/be95718e9f639f05753fc571b0211d34cd48e08b/README.md#L62-L66
    /// [login]: https://github.com/docker/login-action/blob/be95718e9f639f05753fc571b0211d34cd48e08b/README.md#L94-L115
    fn read_container_registry_login(
        &mut self,
        uses: &UsesSpecification,
        inputs: &GivenInputs<'_>,
    ) {
        let password = inputs
            .value_of("password")
            .map_or(HeldValue::Unknown, |value| inputs.holders.value_of(value));
        if password.can_be_job_token() || inputs.has_value("password") != Some(true) {
            self.needs.add_unknown_needs_of(uses);
        }
        let is_the_github_registry = match inputs.value_of("registry") {
            None => Some(false),
            Some(registry) => registry
                .literal()
                .map(|name| name.text_in_the_file().trim() == "ghcr.io"),
        };
        if is_the_github_registry != Some(false) {
            self.credentials
                .job_token_opens_the_github_container_registry =
                (password, is_the_github_registry) == (HeldValue::JobToken, Some(true));
        }
    }

    fn read_published_permissions(
        &mut self,
        published: &PublishedActionPermissions,
        uses: &UsesSpecification,
        inputs: &GivenInputs<'_>,
    ) {
        let token_from_the_input = published
            .token_input
            .filter(|input| inputs.value_of(input).is_some())
            .map(|input| inputs.token_in(input));
        let another_token_can_be_in_the_environment = inputs
            .holders
            .variable("GITHUB_TOKEN")
            .is_some_and(|held| held != HeldValue::JobToken);
        let token = match token_from_the_input {
            Some(token) => token,
            None if another_token_can_be_in_the_environment => HeldValue::PossibleJobToken,
            None => HeldValue::JobToken,
        };
        let can_need_more = published
            .inputs_that_change_the_needs
            .iter()
            .any(|input| inputs.can_be_other_than_false(input));
        if can_need_more {
            self.needs.add_unknown_needs_of(uses);
        }
        let permissions = published.permissions.iter().filter(|permission| {
            !can_need_more || permission.condition == PermissionCondition::EveryUse
        });
        for permission in permissions {
            self.needs.add_need_of_an_action(
                uses,
                (permission.scope, permission.access),
                // Git and the build use their own credentials. Their conditions
                // already account for whether they can use the job token.
                if permission.scope == PermissionScope::IdToken
                    || matches!(
                        permission.condition,
                        PermissionCondition::GitCredentialsHoldJobToken
                            | PermissionCondition::RepositoryBuildReadsJobTokenVariable
                    )
                {
                    HeldValue::JobToken
                } else {
                    token
                },
                self.condition_holds(permission.condition, inputs),
            );
        }
    }

    /// Whether the condition holds, or `None` when the file leaves that open.
    fn condition_holds(
        &self,
        condition: PermissionCondition,
        inputs: &GivenInputs<'_>,
    ) -> Option<bool> {
        match condition {
            PermissionCondition::EveryUse => Some(true),
            PermissionCondition::InputIsTrue(input) => inputs.is_true(input, false),
            PermissionCondition::InputIsGiven(input) => inputs.has_value(input),
            PermissionCondition::InputIsMissing(input) => {
                inputs.has_value(input).map(|has_value| !has_value)
            }
            PermissionCondition::InputHoldsNoneOf(input, values) => {
                if inputs.has_value(input) == Some(false) {
                    return Some(false);
                }
                let text = inputs.value_of(input)?.literal()?.text_in_the_file();
                Some(!values.contains(&text.trim()))
            }
            PermissionCondition::FirstInputIsGivenAndSecondIsMissing(first, second) => {
                match (inputs.has_value(first), inputs.has_value(second)) {
                    (Some(false), _) | (_, Some(true)) => Some(false),
                    (Some(true), Some(false)) => Some(true),
                    (None, _) | (_, None) => None,
                }
            }
            PermissionCondition::WorkflowRunsOnPullRequests => self.workflow_runs_on_pull_requests,
            PermissionCondition::ConfigurationDecidesOnPullRequests => {
                (self.workflow_runs_on_pull_requests == Some(false)).then_some(false)
            }
            PermissionCondition::GitCredentialsHoldJobToken => match self.credentials.git {
                None | Some(GitCredentials::WithoutJobToken) => Some(false),
                Some(GitCredentials::JobTokenForOwnRepository) => Some(true),
                Some(GitCredentials::PossibleJobToken | GitCredentials::Unknown) => None,
            },
            PermissionCondition::RepositoryLabelsDecide => None,
            PermissionCondition::RepositoryBuildReadsJobTokenVariable => {
                (!inputs.holders.could_expose_job_token()).then_some(false)
            }
        }
    }

    /// Reads the steps of a composite action in the repository. The code of any other action can
    /// use the job token for more than the file shows.
    fn read_action_outside_table(
        &mut self,
        document: &'project ProjectDocument,
        uses: &'project UsesSpecification,
        inputs: &GivenInputs<'_>,
    ) {
        let Some((action_document, manifest)) = self.composite_action_in_repository(document, uses)
        else {
            self.needs.add_unknown_needs_of(uses);
            return;
        };
        if self
            .composite_actions_around
            .iter()
            .any(|around| around.id() == action_document.id())
        {
            return;
        }
        let holders = inputs
            .holders
            .inside_composite_action(inputs.tokens_in_inputs_of(manifest));
        self.composite_actions_around.push(action_document);
        self.read_steps(
            action_document,
            StepSequenceOwner::CompositeAction { manifest },
            &holders,
        );
        self.composite_actions_around.pop();
        let an_output_can_hold_the_job_token = manifest
            .outputs
            .iter()
            .flat_map(|section| &section.declarations)
            .filter_map(|output| output.value.given())
            .any(|value| holders.value_of(value).can_be_job_token());
        if an_output_can_hold_the_job_token {
            self.needs.add_unknown_needs_of(uses);
        }
    }

    fn composite_action_in_repository(
        &self,
        document: &ProjectDocument,
        uses: &UsesSpecification,
    ) -> Option<(&'project ProjectDocument, &'project ActionManifest)> {
        let (UsesReference::Workspace { .. } | UsesReference::SelfRepository { .. }) =
            uses.reference
        else {
            return None;
        };
        let resolution = self
            .project
            .uses_resolution(UsesSiteId::step(document.id(), uses))?;
        let UsesResolution::Action(action) = resolution else {
            return None;
        };
        let ActionDeclaration::ManifestFile { manifest } =
            &self.project.action(action)?.declaration
        else {
            return None;
        };
        let action_document = self.project.document(*manifest)?;
        let manifest = action_document.action_manifest()?;
        let ActionExecution::Composite(_) = manifest.runs.as_ref()?.execution else {
            return None;
        };
        Some((action_document, manifest))
    }
}

/// Without a known runner the script runs in bash or pwsh.
fn dialect_of_a_posix_shell(choice: &ScriptReaderChoice) -> Option<ShellDialect> {
    match choice {
        ScriptReaderChoice::ReadsTheScriptAs(ScriptReaderLanguage::PosixShell(dialect)) => {
            Some(*dialect)
        }
        ScriptReaderChoice::Unread(UncheckedScriptShell::UnknownCommand(_)) => {
            Some(ShellDialect::Bash)
        }
        ScriptReaderChoice::ReadsTheScriptAs(_)
        | ScriptReaderChoice::ShellStopsBeforeTheScript
        | ScriptReaderChoice::LanguageWithoutReader { .. }
        | ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation { .. }) => None,
    }
}

/// `owner/repository/path` in lower case, for an action of github.com.
fn name_of_repository_action(uses: &UsesSpecification) -> Option<String> {
    let UsesReference::Repository(reference) = &uses.reference else {
        return None;
    };
    if !matches!(
        reference.host,
        ActionHost::DefaultHost | ActionHost::SelfHost
    ) {
        return None;
    }
    let subpath = reference
        .subpath
        .as_deref()
        .map(|path| format!("/{}", path.trim_matches('/')))
        .unwrap_or_default();
    Some(format!("{}/{}{subpath}", reference.owner, reference.repository).to_ascii_lowercase())
}

/// Whether the file shows the name of every entry of an `env` or a `with`.
fn file_shows_every_name(mapping: Option<&Templated<StepInputs>>) -> bool {
    mapping.is_none_or(|mapping| {
        mapping.literal().is_some_and(|mapping| {
            mapping
                .entries
                .iter()
                .all(|entry| matches!(entry, TemplatedMappingEntry::Named { .. }))
        })
    })
}

/// The `with` of a step, read with the places that hold the job token.
struct GivenInputs<'step> {
    inputs: Option<&'step Templated<StepInputs>>,
    holders: &'step JobTokenHolders,
}

impl<'step> GivenInputs<'step> {
    fn value_of(&self, input: &str) -> Option<&'step Templated<LiteralActionInput>> {
        let inputs = self.inputs?.literal()?;
        inputs.entries.iter().find_map(|entry| match entry {
            TemplatedMappingEntry::Named { name, value }
                if name.value.eq_ignore_ascii_case(input) =>
            {
                Some(value)
            }
            TemplatedMappingEntry::Named { .. }
            | TemplatedMappingEntry::ComputedName { .. }
            | TemplatedMappingEntry::Inserted { .. } => None,
        })
    }

    /// Whether the input has a value, or `None` when an expression can leave it empty.
    fn has_value(&self, input: &str) -> Option<bool> {
        self.value_of(input)
            .map_or(Some(false), |value| self.holders.has_text(value))
    }

    fn can_be_other_than_false(&self, input: &str) -> bool {
        self.has_value(input) != Some(false)
            && self
                .value_of(input)
                .and_then(Templated::literal)
                .is_none_or(|value| {
                    !value
                        .text_in_the_file()
                        .trim()
                        .eq_ignore_ascii_case("false")
                })
    }

    /// Whether the input is `true`, or `None` when an expression gives its value.
    fn is_true(&self, input: &str, default: bool) -> Option<bool> {
        if self.has_value(input) == Some(false) {
            return Some(default);
        }
        let text = self.value_of(input)?.literal()?.text_in_the_file();
        Some(text.trim().eq_ignore_ascii_case("true"))
    }

    /// The token of an input that defaults to the job token.
    fn token_in(&self, input: &str) -> HeldValue {
        match self.value_of(input) {
            None => HeldValue::JobToken,
            Some(_) if self.has_value(input) == Some(false) => HeldValue::PossibleJobToken,
            Some(value) => self.holders.value_of(value),
        }
    }

    fn tokens_in_inputs_of(&self, manifest: &ActionManifest) -> BTreeMap<String, HeldValue> {
        if !file_shows_every_name(self.inputs) {
            return BTreeMap::new();
        }
        manifest
            .inputs
            .iter()
            .flat_map(|section| &section.declarations)
            .map(|declared| {
                let held = match (self.value_of(&declared.id.value), &declared.default) {
                    (Some(value), _) => self.holders.value_of(value),
                    (None, Some(default)) => JobTokenHolders::default().value_of(default),
                    (None, None) => HeldValue::Other,
                };
                (declared.id.value.to_ascii_lowercase(), held)
            })
            .collect()
    }
}
