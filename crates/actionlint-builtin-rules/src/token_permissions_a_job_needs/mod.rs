mod commands_that_can_run_git_push;
mod github_command_line_permissions;
mod job_token_holders;
mod published_action_permissions;
mod script_token_use;

use std::collections::{BTreeMap, BTreeSet};

use actionlint_project_model::step_shells::{CustomShells, ShellDialect, UncheckedScriptShell};
use actionlint_project_model::{
    ActionDeclaration, Project, ProjectDocument, StepPosition, StepSequenceInvocation, StepSite,
    UsesResolution, UsesSiteId, steps_of_sequence_owner,
};
use actionlint_run_script_reading::{
    ScriptReaderChoice, ScriptReaderLanguage, distinct_script_reader_choices, read_shell_commands,
};
use actionlint_workflow_documents::model::{
    ActionExecution, ActionHost, ActionManifest, CalledWorkflowSecrets, Container,
    InterpolatedSegment, Job, JobKind, PermissionGrant, PermissionScope, Permissions,
    ReusableWorkflowCallJob, RunScriptStep, ScalarValue, Step, StepExecution, StepInputs,
    StepRunningJob, StepSequenceItems, StepSequenceOwner, Templated, TemplatedMappingEntry,
    TriggerEvent, TriggerEventName, UsesActionStep, UsesReference, UsesSpecification, Workflow,
};
use actionlint_workflow_documents::model_queries::{StaticCondition, static_condition};

use crate::permission_levels::{AccessRank, access_of, all_permission_scopes};
use crate::token_permissions_a_job_needs::job_token_holders::{
    JobTokenHolders, OutputWithTheJobToken, is_the_repository_of_the_workflow,
};
use crate::token_permissions_a_job_needs::published_action_permissions::{
    PermissionCondition, PublishedActionPermissions, published_permissions_of,
    uses_the_token_only_for_public_downloads_or_never,
};
use crate::token_permissions_a_job_needs::script_token_use::{
    CommandsOfAScript, read_script_token_use,
};

/// Something in a job that gets the job token, or can get it, and whose permissions no source
/// tells.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TokenUseWithoutAKnownNeed {
    Action(String),
    CalledWorkflow(String),
    Command(String),
    ScriptInShell(String),
    /// A script writes the job token to this file, and no known command reads it.
    ReaderOfAFile(String),
}

/// Access to `contents` that a job needs only under a condition that the file leaves open.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PossibleContentsAccess {
    /// The job checks out a repository by its name.
    ReadWhenThisRepositoryIs(String),
    /// The job pushes to a repository that it checks out by its name.
    WriteWhenThisRepositoryIs(String),
    /// `git` holds the job token while this runs code of the repository or of another author.
    WriteWhenItRunsGitPush(TokenUseWithoutAKnownNeed),
}

impl PossibleContentsAccess {
    fn access(&self) -> AccessRank {
        match self {
            Self::ReadWhenThisRepositoryIs(_) => AccessRank::Read,
            Self::WriteWhenThisRepositoryIs(_) | Self::WriteWhenItRunsGitPush(_) => {
                AccessRank::Write
            }
        }
    }
}

/// The permissions that the steps of a job show, and what the job holds besides them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct TokenPermissionsAJobNeeds {
    access: BTreeMap<PermissionScope, AccessRank>,
    uses_without_a_known_need: BTreeSet<TokenUseWithoutAKnownNeed>,
    possible_contents_access: BTreeSet<PossibleContentsAccess>,
}

impl TokenPermissionsAJobNeeds {
    /// Whether the job holds nothing that can need more than [`access`](Self::access).
    pub(crate) fn are_certain(&self) -> bool {
        self.uses_without_a_known_need.is_empty() && self.possible_contents_access.is_empty()
    }

    pub(crate) fn access(&self) -> &BTreeMap<PermissionScope, AccessRank> {
        &self.access
    }

    pub(crate) fn uses_without_a_known_need(&self) -> &BTreeSet<TokenUseWithoutAKnownNeed> {
        &self.uses_without_a_known_need
    }

    pub(crate) fn possible_contents_access(&self) -> &BTreeSet<PossibleContentsAccess> {
        &self.possible_contents_access
    }

    fn without_possible_access_that_the_job_has_anyway(mut self) -> Self {
        let certain = self.access.get(&PermissionScope::Contents).copied();
        let possible_writes: BTreeSet<String> = self
            .possible_contents_access
            .iter()
            .filter_map(|possible| match possible {
                PossibleContentsAccess::WriteWhenThisRepositoryIs(name) => Some(name.clone()),
                PossibleContentsAccess::ReadWhenThisRepositoryIs(_)
                | PossibleContentsAccess::WriteWhenItRunsGitPush(_) => None,
            })
            .collect();
        self.possible_contents_access.retain(|possible| {
            let is_part_of_a_possible_write = matches!(
                possible,
                PossibleContentsAccess::ReadWhenThisRepositoryIs(name) if possible_writes.contains(name)
            );
            certain.is_none_or(|certain| possible.access() > certain)
                && !is_part_of_a_possible_write
        });
        self
    }

    fn add(&mut self, scope: PermissionScope, access: AccessRank) {
        let known = self.access.entry(scope).or_insert(access);
        *known = access.max(*known);
    }

    fn add_unknown(&mut self, token_use: TokenUseWithoutAKnownNeed) {
        self.uses_without_a_known_need.insert(token_use);
    }

    fn add_possible_contents_access(&mut self, possible: PossibleContentsAccess) {
        self.possible_contents_access.insert(possible);
    }
}

/// What `git` in the workspace uses to reach the remote repository.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum GitCredentials {
    #[default]
    WithoutTheJobToken,
    JobTokenForTheOwnRepository,
    /// The name stands in the file, and the repository of the workflow can have that name.
    JobTokenForTheRepositoryNamed(String),
}

/// The credentials that a step leaves for the steps after it.
#[derive(Debug, Clone, Default)]
struct CredentialsOfAJob {
    git: GitCredentials,
    github_command_line_is_logged_in: bool,
    /// The variables with the job token that a script wrote to the file that `GITHUB_ENV` names.
    variables_for_later_steps: BTreeSet<VariableForLaterSteps>,
    files_with_the_job_token: BTreeMap<String, UseOfAFileWithTheJobToken>,
    container_registry_login: ContainerRegistryLogin,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum VariableForLaterSteps {
    Named(String),
    WithoutAKnownName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UseOfAFileWithTheJobToken {
    NotSeen,
    ByAKnownCommand,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum ContainerRegistryLogin {
    #[default]
    NotLoggedIn,
    LoggedInWithTheJobToken {
        login: TokenUseWithoutAKnownNeed,
    },
    LoggedInAndUsed,
}

impl CredentialsOfAJob {
    /// Whether a script of the repository finds the job token in a file or calls a `gh` that is
    /// logged in with it.
    fn other_programs_find_the_job_token(&self) -> bool {
        self.github_command_line_is_logged_in || !self.files_with_the_job_token.is_empty()
    }

    fn uses_without_a_known_need_at_the_end(self) -> Vec<TokenUseWithoutAKnownNeed> {
        let login = match self.container_registry_login {
            ContainerRegistryLogin::LoggedInWithTheJobToken { login } => Some(login),
            ContainerRegistryLogin::NotLoggedIn | ContainerRegistryLogin::LoggedInAndUsed => None,
        };
        self.files_with_the_job_token
            .into_iter()
            .filter(|(_, file_use)| *file_use == UseOfAFileWithTheJobToken::NotSeen)
            .map(|(file, _)| TokenUseWithoutAKnownNeed::ReaderOfAFile(file))
            .chain(login)
            .collect()
    }

    fn note_a_possible_git_push(
        &self,
        needs: &mut TokenPermissionsAJobNeeds,
        pushing: TokenUseWithoutAKnownNeed,
    ) {
        if self.git != GitCredentials::WithoutTheJobToken {
            needs.add_possible_contents_access(PossibleContentsAccess::WriteWhenItRunsGitPush(
                pushing,
            ));
        }
    }

    fn push_with_git(&self, needs: &mut TokenPermissionsAJobNeeds) {
        match &self.git {
            GitCredentials::WithoutTheJobToken => {}
            GitCredentials::JobTokenForTheOwnRepository => {
                needs.add(PermissionScope::Contents, AccessRank::Write);
            }
            GitCredentials::JobTokenForTheRepositoryNamed(name) => {
                needs.add_possible_contents_access(
                    PossibleContentsAccess::WriteWhenThisRepositoryIs(name.clone()),
                );
            }
        }
    }

    fn log_in_to_the_container_registry(&mut self, login: TokenUseWithoutAKnownNeed) {
        self.container_registry_login = ContainerRegistryLogin::LoggedInWithTheJobToken { login };
    }

    fn explain_the_container_registry_login(&mut self) {
        if self.container_registry_login != ContainerRegistryLogin::NotLoggedIn {
            self.container_registry_login = ContainerRegistryLogin::LoggedInAndUsed;
        }
    }

    fn push_images(&mut self, needs: &mut TokenPermissionsAJobNeeds) {
        if self.container_registry_login != ContainerRegistryLogin::NotLoggedIn {
            needs.add(PermissionScope::Packages, AccessRank::Write);
        }
        self.explain_the_container_registry_login();
    }
}

pub(crate) fn token_permissions_a_job_needs(
    project: &Project,
    document: &ProjectDocument,
    workflow: &Workflow,
    job: &Job,
) -> TokenPermissionsAJobNeeds {
    let mut reading = JobReading {
        project,
        workflow_runs_on_pull_requests: runs_on_pull_requests(workflow),
        invocation_of_the_job: StepSequenceInvocation::of_job(workflow, job),
        credentials: CredentialsOfAJob::default(),
        outputs_of_the_current_step: BTreeSet::new(),
        documents_around: Vec::new(),
        needs: TokenPermissionsAJobNeeds::default(),
    };
    reading.read_job(document, workflow, job, &JobTokenHolders::default());
    reading
        .needs
        .without_possible_access_that_the_job_has_anyway()
}

fn runs_on_pull_requests(workflow: &Workflow) -> bool {
    workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .any(|trigger| {
            matches!(
                trigger.event.value,
                TriggerEventName::Known(
                    TriggerEvent::PullRequest
                        | TriggerEvent::PullRequestReview
                        | TriggerEvent::PullRequestReviewComment
                        | TriggerEvent::PullRequestTarget
                )
            )
        })
}

struct JobReading<'project> {
    project: &'project Project,
    workflow_runs_on_pull_requests: bool,
    invocation_of_the_job: StepSequenceInvocation<'project>,
    credentials: CredentialsOfAJob,
    outputs_of_the_current_step: BTreeSet<OutputWithTheJobToken>,
    /// The called workflows and composite actions around the current step, outermost first.
    documents_around: Vec<&'project ProjectDocument>,
    needs: TokenPermissionsAJobNeeds,
}

impl<'project> JobReading<'project> {
    fn read_job(
        &mut self,
        document: &'project ProjectDocument,
        workflow: &'project Workflow,
        job: &'project Job,
        holders: &JobTokenHolders,
    ) {
        match &job.kind {
            JobKind::StepRunning(step_running) => {
                let holders = holders
                    .with_environment(workflow.environment_variables.as_ref())
                    .with_environment(step_running.environment_variables.as_ref());
                self.credentials = CredentialsOfAJob::default();
                self.invocation_of_the_job = StepSequenceInvocation::of_job(workflow, job);
                self.read_container_credentials(step_running, &holders);
                self.read_steps(document, StepSequenceOwner::Job { workflow, job }, &holders);
                for unknown in
                    std::mem::take(&mut self.credentials).uses_without_a_known_need_at_the_end()
                {
                    self.needs.add_unknown(unknown);
                }
            }
            JobKind::ReusableWorkflowCall(call) => {
                self.read_reusable_workflow_call(document, call, holders);
            }
        }
    }

    /// GitHub fails the run at startup when a job of the called workflow declares more access than
    /// the caller grants.
    fn read_reusable_workflow_call(
        &mut self,
        document: &'project ProjectDocument,
        call: &'project ReusableWorkflowCallJob,
        holders: &JobTokenHolders,
    ) {
        let Some(uses) = &call.uses else {
            return;
        };
        let unknown = TokenUseWithoutAKnownNeed::CalledWorkflow(uses.text.value.clone());
        let resolution = self
            .project
            .uses_resolution(UsesSiteId::job(document.id(), uses));
        let callee = match resolution {
            Some(UsesResolution::ReusableWorkflow(callee)) => self.project.document(callee),
            Some(
                UsesResolution::Action(_)
                | UsesResolution::LocalWorkflowFileMissing
                | UsesResolution::DependsOnCallerCheckout,
            )
            | None => None,
        };
        let Some((callee, workflow)) = callee.and_then(|callee| Some((callee, callee.workflow()?)))
        else {
            self.needs.add_unknown(unknown);
            return;
        };
        if self.is_inside(callee) {
            return;
        }
        let holders =
            JobTokenHolders::of_called_workflow(secrets_with_the_job_token(call, holders));
        self.documents_around.push(callee);
        for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
            match job.permissions.as_ref().or(workflow.permissions.as_ref()) {
                Some(permissions) => self.read_declared_permissions(permissions, &unknown),
                None => self.read_job(callee, workflow, job, &holders),
            }
        }
        self.documents_around.pop();
    }

    fn read_declared_permissions(
        &mut self,
        permissions: &Permissions,
        unknown: &TokenUseWithoutAKnownNeed,
    ) {
        match &permissions.grant {
            PermissionGrant::ReadAll | PermissionGrant::WriteAll => {
                self.needs.add_unknown(unknown.clone());
            }
            PermissionGrant::PerScope(_) => {
                for (scope, _) in all_permission_scopes() {
                    let access = access_of(permissions, scope);
                    if access != AccessRank::NoAccess {
                        self.needs.add(scope, access);
                    }
                }
            }
        }
    }

    fn is_inside(&self, document: &ProjectDocument) -> bool {
        self.documents_around
            .iter()
            .any(|around| around.id() == document.id())
    }

    /// The job token opens the container registry of GitHub, `ghcr.io`.
    ///
    /// - [Working with the Container registry][container-registry]
    ///
    /// [container-registry]: https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry#authenticating-in-a-github-actions-workflow
    fn read_container_credentials(&mut self, job: &StepRunningJob, holders: &JobTokenHolders) {
        let services = job
            .services
            .as_ref()
            .and_then(Templated::literal)
            .into_iter()
            .flat_map(|services| &services.entries)
            .filter_map(|entry| match entry {
                TemplatedMappingEntry::Named { value, .. }
                | TemplatedMappingEntry::ComputedName { value, .. } => Some(value),
                TemplatedMappingEntry::Inserted { .. } => None,
            });
        for container in job.container.iter().chain(services) {
            let Some(Container::Configured(configuration)) = container.literal() else {
                continue;
            };
            let pulls_with_the_job_token = configuration
                .credentials
                .as_ref()
                .and_then(Templated::literal)
                .and_then(|credentials| credentials.password.as_ref())
                .is_some_and(|password| holders.reaches_text(password));
            if pulls_with_the_job_token {
                self.needs.add(PermissionScope::Packages, AccessRank::Read);
            }
        }
    }

    /// Returns the holders after the last step.
    fn read_steps(
        &mut self,
        document: &'project ProjectDocument,
        owner: StepSequenceOwner<'project>,
        holders: &JobTokenHolders,
    ) -> JobTokenHolders {
        let mut holders_with_step_outputs = holders.clone();
        for step in steps_of_sequence_owner(owner) {
            let mut holders_before_the_step = holders_with_step_outputs.clone();
            for variable in &self.credentials.variables_for_later_steps {
                match variable {
                    VariableForLaterSteps::Named(name) => {
                        holders_before_the_step.set_variable(name, true);
                    }
                    VariableForLaterSteps::WithoutAKnownName => {
                        holders_before_the_step.add_variable_from_an_earlier_step();
                    }
                }
            }
            let holders = holders_before_the_step.with_environment(step.environment_variables());
            match &step.execution {
                StepExecution::RunScript(run) => {
                    if static_condition(run.condition.as_ref()) != StaticCondition::ConstantFalse {
                        self.read_run_step(document, owner, step, run, holders);
                    }
                }
                StepExecution::UsesAction(uses_step) => {
                    if static_condition(uses_step.condition.as_ref())
                        != StaticCondition::ConstantFalse
                    {
                        self.read_uses_step(document, uses_step, &holders);
                    }
                }
                StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => {}
            }
            let outputs = std::mem::take(&mut self.outputs_of_the_current_step);
            if let Some(id) = &step.id {
                holders_with_step_outputs.add_step_outputs(&id.value, outputs);
            }
        }
        holders_with_step_outputs
    }

    fn read_run_step(
        &mut self,
        document: &'project ProjectDocument,
        owner: StepSequenceOwner<'project>,
        step: &'project Step,
        run: &'project RunScriptStep,
        holders: JobTokenHolders,
    ) {
        let Some(script) = &run.script_text else {
            return;
        };
        let shells = StepSite {
            document,
            owner,
            step,
            position: StepPosition::Sequential {
                earlier: StepSequenceItems::StepsOnly(&[]),
            },
        }
        .possible_shells(&self.invocation_of_the_job);
        let mut a_shell_without_a_reader_is_named = false;
        for choice in distinct_script_reader_choices(&shells, &CustomShells::default()) {
            let Some(commands) = commands_of_the_script(&script.text, choice) else {
                continue;
            };
            if let CommandsOfAScript::Unread { .. } = commands
                && std::mem::replace(&mut a_shell_without_a_reader_is_named, true)
            {
                continue;
            }
            let outputs = read_script_token_use(
                &script.text,
                commands,
                holders.clone(),
                &mut self.credentials,
                &mut self.needs,
            );
            self.outputs_of_the_current_step.extend(outputs);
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
        let action = name_of_repository_action(uses);
        match action.as_deref() {
            Some("actions/checkout") => self.read_checkout(&inputs),
            Some("docker/login-action") => self.read_container_registry_login(uses, &inputs),
            Some(action @ ("docker/build-push-action" | "docker/bake-action")) => {
                self.read_git_context_of_a_docker_build(action, &inputs);
                let pushes = inputs.may_be_true("push")
                    || ["outputs", "set"].iter().any(|input| {
                        inputs.literal_text(input).is_some_and(|text| {
                            text.contains("push=true") || text.contains("type=registry")
                        })
                    });
                if pushes {
                    self.credentials.push_images(&mut self.needs);
                } else {
                    self.credentials.explain_the_container_registry_login();
                }
            }
            Some(action) if uses_the_token_only_for_public_downloads_or_never(action) => {}
            Some(action) => match published_permissions_of(action) {
                Some(published) => self.read_published_permissions(published, uses, &inputs),
                None => self.read_action_without_published_permissions(document, uses, &inputs),
            },
            None => self.read_action_without_published_permissions(document, uses, &inputs),
        }
    }

    /// - the permission: [`README.md`, lines 379 to 384][recommended-permissions]
    /// - the credentials that stay for `git`: [`README.md`, line 33][persisted-credentials]
    ///
    /// [recommended-permissions]: https://github.com/actions/checkout/blob/f548e57e544e1ff5a4c46bf1e1b8685f8e4a348a/README.md#L379-L384
    /// [persisted-credentials]: https://github.com/actions/checkout/blob/f548e57e544e1ff5a4c46bf1e1b8685f8e4a348a/README.md#L33
    fn read_checkout(&mut self, inputs: &GivenInputs<'_>) {
        let uses_the_job_token = inputs.authenticate_with_the_job_token("token");
        let named_repository = inputs.name_of_another_repository();
        if uses_the_job_token {
            match &named_repository {
                Some(name) => self.needs.add_possible_contents_access(
                    PossibleContentsAccess::ReadWhenThisRepositoryIs(name.clone()),
                ),
                None => self.needs.add(PermissionScope::Contents, AccessRank::Read),
            }
        }
        let keeps_credentials = inputs
            .literal_text("persist-credentials")
            .is_none_or(|text| !text.eq_ignore_ascii_case("false"));
        let credentials = if !uses_the_job_token || !keeps_credentials || inputs.is_given("ssh-key")
        {
            GitCredentials::WithoutTheJobToken
        } else {
            match named_repository {
                Some(name) => GitCredentials::JobTokenForTheRepositoryNamed(name),
                None => GitCredentials::JobTokenForTheOwnRepository,
            }
        };
        let leaves_an_earlier_checkout_in_place = inputs.is_given("path");
        if !leaves_an_earlier_checkout_in_place
            || self.credentials.git == GitCredentials::WithoutTheJobToken
            || credentials == GitCredentials::JobTokenForTheOwnRepository
        {
            self.credentials.git = credentials;
        }
    }

    /// Both actions let BuildKit fetch the repository with `github-token`, which defaults to the
    /// job token.
    ///
    /// - `docker/build-push-action`: [`README.md`, lines 46 to 48][build] and
    ///   [line 104][build-token]
    /// - `docker/bake-action` since v6: [`README.md`, lines 34 to 38][bake]
    ///
    /// [build]: https://github.com/docker/build-push-action/blob/c3c9e263c25d99ce0380d002d59b67737d91b0dc/README.md#L46-L48
    /// [build-token]: https://github.com/docker/build-push-action/blob/c3c9e263c25d99ce0380d002d59b67737d91b0dc/README.md#L104
    /// [bake]: https://github.com/docker/bake-action/blob/59cb1203cd42bcefd40a1b6d73b589e48c86040e/README.md#L34-L38
    fn read_git_context_of_a_docker_build(&mut self, action: &str, inputs: &GivenInputs<'_>) {
        let context_input = if action == "docker/bake-action" {
            "source"
        } else {
            "context"
        };
        let builds_from_the_git_context = !inputs.is_given(context_input)
            || inputs.written_text_contains(context_input, "defaultContext");
        if builds_from_the_git_context && inputs.authenticate_with_the_job_token("github-token") {
            self.needs.add(PermissionScope::Contents, AccessRank::Read);
        }
    }

    /// - the job token as the password of `ghcr.io`: [`README.md`, lines 95 to 115][login]
    ///
    /// [login]: https://github.com/docker/login-action/blob/be95718e9f639f05753fc571b0211d34cd48e08b/README.md#L95-L115
    fn read_container_registry_login(
        &mut self,
        uses: &UsesSpecification,
        inputs: &GivenInputs<'_>,
    ) {
        if inputs.is_given("password") && inputs.authenticate_with_the_job_token("password") {
            self.needs.add(PermissionScope::Packages, AccessRank::Read);
            self.credentials
                .log_in_to_the_container_registry(TokenUseWithoutAKnownNeed::Action(
                    uses.text.value.clone(),
                ));
        }
    }

    fn read_published_permissions(
        &mut self,
        published: &PublishedActionPermissions,
        uses: &UsesSpecification,
        inputs: &GivenInputs<'_>,
    ) {
        let asks_for_repository_access = published
            .permissions
            .iter()
            .any(|permission| permission.scope != PermissionScope::IdToken);
        let another_token_in_the_environment = asks_for_repository_access
            && inputs.holders.variable_holds_the_job_token("GITHUB_TOKEN") == Some(false)
            && published
                .token_input
                .is_none_or(|input| !inputs.is_given(input));
        if another_token_in_the_environment {
            self.needs
                .add_unknown(TokenUseWithoutAKnownNeed::Action(uses.text.value.clone()));
            return;
        }
        let authenticates_with_the_job_token = published
            .token_input
            .is_none_or(|input| inputs.authenticate_with_the_job_token(input));
        for permission in published.permissions {
            if permission.condition == PermissionCondition::GitCredentialsHoldTheJobToken {
                self.credentials.push_with_git(&mut self.needs);
                continue;
            }
            let asks_for_an_open_id_connect_token = permission.scope == PermissionScope::IdToken;
            if (authenticates_with_the_job_token || asks_for_an_open_id_connect_token)
                && self.condition_holds(permission.condition, inputs)
            {
                self.needs.add(permission.scope, permission.access);
            }
        }
    }

    fn condition_holds(&self, condition: PermissionCondition, inputs: &GivenInputs<'_>) -> bool {
        match condition {
            PermissionCondition::EveryUse => true,
            PermissionCondition::InputMayBeTrue(input) => inputs.may_be_true(input),
            PermissionCondition::InputIsGiven(input) => inputs.is_given(input),
            PermissionCondition::InputIsMissing(input) => !inputs.is_given(input),
            PermissionCondition::InputHoldsAnotherValueThan(input, value) => {
                inputs.is_given(input) && inputs.literal_text(input) != Some(value)
            }
            PermissionCondition::FirstInputIsGivenAndSecondIsMissing(first, second) => {
                inputs.is_given(first) && !inputs.is_given(second)
            }
            PermissionCondition::WorkflowRunsOnPullRequests => self.workflow_runs_on_pull_requests,
            PermissionCondition::GitCredentialsHoldTheJobToken => {
                self.credentials.git != GitCredentials::WithoutTheJobToken
            }
        }
    }

    /// A job without `permissions` gets no OpenID Connect token, so an action that asks for one
    /// fails there with every proposal and without one.
    ///
    /// - [OpenID Connect reference][required-permission]
    ///
    /// [required-permission]: https://docs.github.com/en/actions/reference/security/oidc#required-permission
    fn read_action_without_published_permissions(
        &mut self,
        document: &'project ProjectDocument,
        uses: &'project UsesSpecification,
        inputs: &GivenInputs<'_>,
    ) {
        let unknown = TokenUseWithoutAKnownNeed::Action(uses.text.value.clone());
        let gets_the_job_token = inputs.hold_the_job_token()
            || inputs
                .holders
                .variables_with_the_job_token()
                .next()
                .is_some();
        if let UsesReference::ContainerImage { .. } = uses.reference {
            self.read_action_with_code_of_its_own(unknown, gets_the_job_token);
            return;
        }
        let resolution = self
            .project
            .uses_resolution(UsesSiteId::step(document.id(), uses));
        let action = match resolution {
            Some(UsesResolution::Action(action)) => self.project.action(action),
            Some(
                UsesResolution::ReusableWorkflow(_)
                | UsesResolution::LocalWorkflowFileMissing
                | UsesResolution::DependsOnCallerCheckout,
            )
            | None => None,
        };
        let action_document = match action.map(|action| &action.declaration) {
            Some(ActionDeclaration::ManifestFile { manifest }) => self.project.document(*manifest),
            Some(
                ActionDeclaration::DockerfileWithoutManifest { .. }
                | ActionDeclaration::ContainerImageInUses { .. },
            ) => {
                self.read_action_with_code_of_its_own(unknown, gets_the_job_token);
                return;
            }
            None => None,
        };
        let Some((action_document, manifest)) =
            action_document.and_then(|document| Some((document, document.action_manifest()?)))
        else {
            self.needs.add_unknown(unknown);
            return;
        };
        let inputs_with_the_job_token = inputs.names_with_the_job_token_in(manifest);
        match manifest.runs.as_ref().map(|runs| &runs.execution) {
            Some(ActionExecution::Composite(_)) => {
                if self.is_inside(action_document) {
                    return;
                }
                let holders = inputs
                    .holders
                    .inside_composite_action(inputs_with_the_job_token);
                self.documents_around.push(action_document);
                let holders_after_the_steps = self.read_steps(
                    action_document,
                    StepSequenceOwner::CompositeAction { manifest },
                    &holders,
                );
                self.documents_around.pop();
                self.outputs_of_the_current_step = manifest
                    .outputs
                    .iter()
                    .flat_map(|section| &section.declarations)
                    .filter(|output| {
                        output
                            .value
                            .given()
                            .is_some_and(|value| holders_after_the_steps.reaches_text(value))
                    })
                    .map(|output| {
                        OutputWithTheJobToken::Named(output.id.value.to_ascii_lowercase())
                    })
                    .collect();
            }
            Some(ActionExecution::JavaScript(_) | ActionExecution::Container(_)) => {
                self.read_action_with_code_of_its_own(
                    unknown,
                    gets_the_job_token || !inputs_with_the_job_token.is_empty(),
                );
            }
            Some(ActionExecution::Plugin(_) | ActionExecution::Undetermined) | None => {
                self.needs.add_unknown(unknown);
            }
        }
    }

    /// The action finds the workspace of the job, with the credentials of `git` in it.
    fn read_action_with_code_of_its_own(
        &mut self,
        action: TokenUseWithoutAKnownNeed,
        gets_the_job_token: bool,
    ) {
        if gets_the_job_token {
            self.needs.add_unknown(action);
        } else {
            self.credentials
                .note_a_possible_git_push(&mut self.needs, action);
        }
    }
}

/// The commands of the script, or `None` when the shell stops before it.
fn commands_of_the_script(script: &str, choice: ScriptReaderChoice) -> Option<CommandsOfAScript> {
    let without_a_reader = |shell: &str| CommandsOfAScript::Unread {
        shell: shell.to_owned(),
    };
    let commands = match choice {
        ScriptReaderChoice::ShellStopsBeforeTheScript => return None,
        ScriptReaderChoice::ReadsTheScriptAs(ScriptReaderLanguage::PosixShell(dialect)) => {
            shell_commands_of(script, dialect)
        }
        ScriptReaderChoice::ReadsTheScriptAs(ScriptReaderLanguage::Python) => {
            without_a_reader("python")
        }
        ScriptReaderChoice::ReadsTheScriptAs(ScriptReaderLanguage::JavaScript) => {
            without_a_reader("node")
        }
        ScriptReaderChoice::ReadsTheScriptAs(ScriptReaderLanguage::Rust) => {
            without_a_reader("rust")
        }
        ScriptReaderChoice::LanguageWithoutReader { command, .. } => without_a_reader(&command),
        ScriptReaderChoice::Unread(UncheckedScriptShell::UnsupportedInvocation {
            command, ..
        }) if !command
            .split_whitespace()
            .any(|word| matches!(word, "bash" | "sh")) =>
        {
            without_a_reader(&command)
        }
        // A wrapper such as `nix develop --command bash {0}` runs bash. Without a known runner
        // the script runs in bash or pwsh, and most scripts of such a job run in both.
        ScriptReaderChoice::Unread(
            UncheckedScriptShell::UnsupportedInvocation { .. }
            | UncheckedScriptShell::UnknownCommand(_),
        ) => shell_commands_of(script, ShellDialect::Bash),
    };
    Some(commands)
}

fn shell_commands_of(script: &str, dialect: ShellDialect) -> CommandsOfAScript {
    match read_shell_commands(script, dialect) {
        Ok(commands) => CommandsOfAScript::Read(commands),
        Err(_) => CommandsOfAScript::Unread {
            shell: match dialect {
                ShellDialect::Bash => "bash".to_owned(),
                ShellDialect::Sh => "sh".to_owned(),
            },
        },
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

fn secrets_with_the_job_token(
    call: &ReusableWorkflowCallJob,
    holders: &JobTokenHolders,
) -> BTreeSet<String> {
    let Some(CalledWorkflowSecrets::Passed(secrets)) = &call.secrets else {
        return BTreeSet::new();
    };
    secrets
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TemplatedMappingEntry::Named { name, value } => holders
                .reaches_text::<ScalarValue>(value)
                .then(|| name.value.to_ascii_lowercase()),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        })
        .collect()
}

/// The `with` of a step, read with the places that hold the job token.
struct GivenInputs<'step> {
    inputs: Option<&'step Templated<StepInputs>>,
    holders: &'step JobTokenHolders,
}

impl<'step> GivenInputs<'step> {
    fn named(&self) -> impl Iterator<Item = (&'step str, &'step Templated<String>)> {
        self.inputs
            .and_then(Templated::literal)
            .into_iter()
            .flat_map(|inputs| &inputs.entries)
            .filter_map(|entry| match entry {
                TemplatedMappingEntry::Named { name, value } => Some((name.value.as_str(), value)),
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
    }

    fn value_of(&self, input: &str) -> Option<&'step Templated<String>> {
        self.named()
            .find(|(name, _)| name.eq_ignore_ascii_case(input))
            .map(|(_, value)| value)
    }

    /// The text of an input that is written without an expression and holds more than white space.
    fn literal_text(&self, input: &str) -> Option<&'step str> {
        self.value_of(input)?
            .literal()
            .map(|text| text.trim())
            .filter(|text| !text.is_empty())
    }

    /// The `repository` of a checkout as written, unless it is the repository of the workflow.
    fn name_of_another_repository(&self) -> Option<String> {
        let value = self.value_of("repository")?;
        if is_the_repository_of_the_workflow(value) {
            return None;
        }
        let expression_as_written = |text: &str| format!("${{{{ {} }}}}", text.trim());
        let written = match value {
            Templated::Literal(text) => text.value.trim().to_owned(),
            Templated::SingleExpression(expression) => expression_as_written(&expression.text),
            Templated::Interpolated(interpolated) => interpolated
                .segments
                .iter()
                .map(|segment| match segment {
                    InterpolatedSegment::Text(text) => text.value.clone(),
                    InterpolatedSegment::Expression(expression) => {
                        expression_as_written(&expression.text)
                    }
                })
                .collect(),
        };
        (!written.is_empty()).then_some(written)
    }

    fn written_text_contains(&self, input: &str, searched: &str) -> bool {
        match self.value_of(input) {
            None | Some(Templated::SingleExpression(_)) => false,
            Some(Templated::Literal(text)) => text.value.contains(searched),
            Some(Templated::Interpolated(interpolated)) => {
                interpolated.segments.iter().any(|segment| match segment {
                    InterpolatedSegment::Text(text) => text.value.contains(searched),
                    InterpolatedSegment::Expression(_) => false,
                })
            }
        }
    }

    fn is_given(&self, input: &str) -> bool {
        self.value_of(input)
            .is_some_and(|value| value.literal().is_none_or(|text| !text.trim().is_empty()))
    }

    fn may_be_true(&self, input: &str) -> bool {
        self.is_given(input)
            && self
                .literal_text(input)
                .is_none_or(|text| text.eq_ignore_ascii_case("true"))
    }

    /// Whether the action uses the job token, which it does without the input.
    fn authenticate_with_the_job_token(&self, token_input: &str) -> bool {
        !self.is_given(token_input)
            || self
                .value_of(token_input)
                .is_some_and(|value| self.holders.reaches_text(value))
    }

    fn hold_the_job_token(&self) -> bool {
        match self.inputs {
            None => false,
            Some(Templated::Literal(_)) => self
                .named()
                .any(|(_, value)| self.holders.reaches_text(value)),
            Some(whole @ (Templated::SingleExpression(_) | Templated::Interpolated(_))) => {
                self.holders.reaches_text(whole)
            }
        }
    }

    fn names_with_the_job_token_in(&self, manifest: &ActionManifest) -> BTreeSet<String> {
        let inside_the_manifest = JobTokenHolders::default();
        let declared_defaults = manifest
            .inputs
            .iter()
            .flat_map(|section| &section.declarations)
            .filter(|input| self.value_of(&input.id.value).is_none())
            .filter(|input| {
                input
                    .default
                    .as_ref()
                    .is_some_and(|default| inside_the_manifest.reaches_text(default))
            })
            .map(|input| input.id.value.to_ascii_lowercase());
        let given = self
            .named()
            .filter(|(_, value)| self.holders.reaches_text(*value))
            .map(|(name, _)| name.to_ascii_lowercase());
        declared_defaults.chain(given).collect()
    }
}
