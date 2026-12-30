use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use actionlint_workflow::model::ActionHost;
use actionlint_workflow::model::DocumentKind;
use actionlint_workflow::model::RepositoryReference;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::UsesReference;
use actionlint_workflow::model::is_full_commit_object_id;

use crate::host::CachedRevisionResolution;
use crate::host::CommitId;
use crate::host::CommittedFileLocation;
use crate::host::DirectoryEntryKind;
use crate::host::FileSystem;
use crate::host::FileSystemFailure;
use crate::host::RemoteCommit;
use crate::host::RemoteFileContent;
use crate::host::RemoteRepositoryFiles;
use crate::host::RemoteRetrievalFailure;
use crate::host::RevisionResolution;
use crate::loading::discovered::DiscoveredProject;
use actionlint_semantic::ACTION_MANIFEST_NAMES;
use actionlint_semantic::Action;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::ActionId;
use actionlint_semantic::ActionIdentity;
use actionlint_semantic::CachedAnswerAfterRefetchFailure;
use actionlint_semantic::CheckoutBeforeStep;
use actionlint_semantic::DocumentId;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilderError;
use actionlint_semantic::ReferenceUnavailability;
use actionlint_semantic::RemoteFileLocation;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;
use actionlint_semantic::RepositoryFileScope;
use actionlint_semantic::StepReference;
use actionlint_semantic::UnavailableReference;
use actionlint_semantic::UsesCaller;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSiteId;
use actionlint_semantic::cancellation::AnalysisCancellation;
use actionlint_semantic::cancellation::AnalysisCancelled;
use actionlint_semantic::cancellation::CancellationCheckpoint;
use actionlint_semantic::checkout_before_step;
use actionlint_semantic::classify_discovered_file;
use actionlint_semantic::repository_path_in_action_directory;

/// The runner looks for these names in this order.
///
/// - [`ActionManager.cs`, lines 1436 and 1437][dockerfile-names]
///
/// [dockerfile-names]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1436-L1437
const DOCKERFILE_NAMES: [&str; 2] = ["Dockerfile", "dockerfile"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionError {
    Project {
        path: PathBuf,
        error: ProjectBuilderError,
    },
    Cancelled(AnalysisCancelled),
}

impl fmt::Display for ResolutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Project { path, error } => write!(formatter, "{}: {error}", path.display()),
            Self::Cancelled(cancelled) => cancelled.fmt(formatter),
        }
    }
}

impl Error for ResolutionError {}

struct PendingUsesSite {
    id: UsesSiteId,
    text: String,
    reference: UsesReference,
    caller: UsesCaller,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RemoteActionDirectory {
    revision: RemoteRevision,
    directory: String,
}

type RemoteOutcome<T> = Result<T, ReferenceUnavailability>;

enum RevisionSource {
    DeclaringDocument,
    Explicit,
}

enum FetchedRemoteFile {
    Found(String),
    NotFound,
}

enum RepositoryFileRead {
    Text(String),
    NoFile,
    Unreadable(ReferenceUnavailability),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AnswerFromCache {
    remote: String,
    refetch_failure: String,
}

#[derive(Debug, Clone)]
struct Remembered<T> {
    outcome: RemoteOutcome<T>,
    answers_from_cache: Vec<AnswerFromCache>,
}

struct ReferenceResolver<'host> {
    project: DiscoveredProject,
    file_system: &'host dyn FileSystem,
    remote: &'host dyn RemoteRepositoryFiles,
    actions_by_directory: BTreeMap<String, RemoteOutcome<ActionId>>,
    commits: BTreeMap<RemoteRevision, Result<RevisionResolution, RemoteRetrievalFailure>>,
    remote_actions: BTreeMap<(RemoteCommit, String), Remembered<Option<ActionId>>>,
    remote_workflows: BTreeMap<CommittedFileLocation, Remembered<Option<DocumentId>>>,
    answers_from_cache_for_site: Vec<AnswerFromCache>,
    container_actions: BTreeMap<String, ActionId>,
}

pub fn resolve_references(
    project: DiscoveredProject,
    file_system: &dyn FileSystem,
    remote: &dyn RemoteRepositoryFiles,
) -> Result<Project, ResolutionError> {
    resolve_references_in_discovered_project(
        project,
        file_system,
        remote,
        &AnalysisCancellation::never_cancelled(),
    )
    .map(|project| project.into_builder().build())
}

pub fn resolve_references_in_discovered_project(
    project: DiscoveredProject,
    file_system: &dyn FileSystem,
    remote: &dyn RemoteRepositoryFiles,
    cancellation: &AnalysisCancellation,
) -> Result<DiscoveredProject, ResolutionError> {
    let mut resolver = ReferenceResolver {
        project,
        file_system,
        remote,
        actions_by_directory: BTreeMap::new(),
        commits: BTreeMap::new(),
        remote_actions: BTreeMap::new(),
        remote_workflows: BTreeMap::new(),
        container_actions: BTreeMap::new(),
        answers_from_cache_for_site: Vec::new(),
    };
    let mut attempted = BTreeSet::new();
    loop {
        let pending: Vec<PendingUsesSite> = resolver
            .project
            .builder()
            .uses_sites()
            .into_iter()
            .filter(|site| attempted.insert(site.id))
            .map(|site| PendingUsesSite {
                id: site.id,
                text: site.specification.text.value.clone(),
                reference: site.specification.reference.clone(),
                caller: site.caller,
            })
            .collect();
        if pending.is_empty() {
            return Ok(resolver.project);
        }
        for site in pending {
            cancellation
                .stop_when_requested()
                .map_err(ResolutionError::Cancelled)?;
            resolver.resolve(&site)?;
        }
    }
}

impl ReferenceResolver<'_> {
    fn resolve(&mut self, site: &PendingUsesSite) -> Result<(), ResolutionError> {
        self.answers_from_cache_for_site.clear();
        let declaring_revision = self
            .project
            .builder_mut()
            .remote_document_revision(site.id.document)
            .cloned();
        let outcome = match (&site.reference, site.caller, declaring_revision) {
            (UsesReference::Workspace { .. }, UsesCaller::Step(_), Some(_)) => {
                Ok(Some(UsesResolution::DependsOnCallerCheckout))
            }
            (UsesReference::Workspace { path }, UsesCaller::Step(step), None) => {
                match self.workspace_path_in_repository(site.id.document, step, path) {
                    WorkspacePath::InRepository(directory) => self
                        .action_in(self.map_source(directory))?
                        .map(|action| Some(UsesResolution::Action(action))),
                    WorkspacePath::LeavesRepository => {
                        Err(ReferenceUnavailability::PathLeavesTheRepository)
                    }
                    WorkspacePath::Undetermined => Ok(None),
                }
            }
            (UsesReference::SelfRepository { path }, UsesCaller::Step(_), None) => {
                match repository_path(path) {
                    Some(directory) => self
                        .action_in(self.map_source(directory))?
                        .map(|action| Some(UsesResolution::Action(action))),
                    None => Err(ReferenceUnavailability::PathLeavesTheRepository),
                }
            }
            (UsesReference::SelfRepository { path }, UsesCaller::Step(_), Some(revision)) => {
                match repository_path(path) {
                    Some(directory) => self
                        .remote_action(
                            RemoteActionDirectory {
                                revision,
                                directory,
                            },
                            RevisionSource::DeclaringDocument,
                        )?
                        .map(|action| Some(UsesResolution::Action(action))),
                    None => Err(ReferenceUnavailability::PathLeavesTheRepository),
                }
            }
            (UsesReference::SelfRepository { path }, UsesCaller::Job(_), None) => {
                match reachable_workflow_file(path) {
                    Some(file) => self.local_workflow(file)?,
                    None => Ok(None),
                }
            }
            (UsesReference::SelfRepository { path }, UsesCaller::Job(_), Some(revision)) => {
                match reachable_workflow_file(path) {
                    Some(file) => self
                        .remote_workflow(
                            RemoteFileLocation {
                                revision,
                                path: file.to_owned(),
                            },
                            RevisionSource::DeclaringDocument,
                        )?
                        .map(|workflow| Some(UsesResolution::ReusableWorkflow(workflow))),
                    None => Ok(None),
                }
            }
            (UsesReference::Repository(reference), UsesCaller::Step(_), _) => {
                match remote_action_directory(reference) {
                    Ok(Some(directory)) => self
                        .remote_action(directory, RevisionSource::Explicit)?
                        .map(|action| Some(UsesResolution::Action(action))),
                    Ok(None) => Ok(None),
                    Err(unavailability) => Err(unavailability),
                }
            }
            (UsesReference::Repository(reference), UsesCaller::Job(_), _) => {
                match remote_action_directory(reference) {
                    Ok(Some(RemoteActionDirectory {
                        revision,
                        directory,
                    })) if reachable_workflow_file(&directory).is_some() => self
                        .remote_workflow(
                            RemoteFileLocation {
                                revision,
                                path: directory,
                            },
                            RevisionSource::Explicit,
                        )?
                        .map(|workflow| Some(UsesResolution::ReusableWorkflow(workflow))),
                    Ok(Some(_) | None) => Ok(None),
                    Err(unavailability) => Err(unavailability),
                }
            }
            (UsesReference::ContainerImage { image }, UsesCaller::Step(_), _) => self
                .container_action(image)
                .map(|action| Some(UsesResolution::Action(action))),
            (UsesReference::Workspace { .. }, UsesCaller::Job(_), _)
            | (UsesReference::ContainerImage { .. }, UsesCaller::Job(_), _)
            | (UsesReference::UnresolvableRepository(_) | UsesReference::Unknown(_), _, _) => {
                Ok(None)
            }
        };
        let root = self.project.root().to_path_buf();
        let project_error = |error| ResolutionError::Project {
            path: root.clone(),
            error,
        };
        if let Some(commit) = self.resolved_commit_of(&site.reference, &outcome) {
            self.project
                .builder_mut()
                .record_resolved_commit(site.id, commit)
                .map_err(project_error)?;
        }
        // A failed lookup reports the retrieval error itself. Only a successful fallback
        // needs a separate note explaining which cached answer it used.
        if outcome.is_ok() {
            for answer in std::mem::take(&mut self.answers_from_cache_for_site) {
                self.project
                    .builder_mut()
                    .record_cached_answer_after_refetch_failure(CachedAnswerAfterRefetchFailure {
                        site: site.id,
                        remote: answer.remote,
                        refetch_failure: answer.refetch_failure,
                    })
                    .map_err(project_error)?;
            }
        }
        match outcome {
            Ok(Some(resolution)) => self
                .project
                .builder_mut()
                .resolve_uses(site.id, resolution)
                .map_err(project_error),
            Ok(None) => Ok(()),
            Err(reason) => self
                .project
                .builder_mut()
                .record_unavailable_reference(UnavailableReference {
                    site: site.id,
                    reference: site.text.clone(),
                    reason,
                })
                .map_err(project_error),
        }
    }

    fn resolved_commit_of(
        &self,
        reference: &UsesReference,
        outcome: &RemoteOutcome<Option<UsesResolution>>,
    ) -> Option<CommitId> {
        let UsesReference::Repository(reference) = reference else {
            return None;
        };
        let Ok(Some(directory)) = remote_action_directory(reference) else {
            return None;
        };
        // A pin skips the revision request. Reading a file confirms the commit exists.
        if is_full_commit_object_id(&directory.revision.git_ref) && !matches!(outcome, Ok(Some(_)))
        {
            return None;
        }
        match self.commits.get(&directory.revision)? {
            Ok(RevisionResolution::Commit(commit)) => Some(commit.clone()),
            _ => None,
        }
    }

    fn absent_local_file(&self) -> ReferenceUnavailability {
        match self.project.builder().repository_file_scope() {
            RepositoryFileScope::WholeRepository => ReferenceUnavailability::LocalActionMissing,
            RepositoryFileScope::SuppliedFilesOnly => ReferenceUnavailability::OutsideSuppliedFiles,
        }
    }

    /// A checkout of this repository with `path: src` puts the repository into `src` of the
    /// workspace.
    fn workspace_path_in_repository(
        &self,
        document: DocumentId,
        step: StepReference,
        path: &str,
    ) -> WorkspacePath {
        let Some(directory) = repository_path(path) else {
            return WorkspacePath::LeavesRepository;
        };
        let Some(site) = self
            .project
            .builder()
            .document(document)
            .and_then(|document| document.first_step_at(step.step_span))
        else {
            return WorkspacePath::InRepository(directory);
        };
        if let StepSequenceOwner::CompositeAction { .. } = site.owner {
            return WorkspacePath::InRepository(directory);
        }
        match checkout_before_step(site.document, site.owner, site.position, &directory) {
            CheckoutBeforeStep::NoCheckoutStep => WorkspacePath::InRepository(directory),
            CheckoutBeforeStep::ProjectRepository {
                directory: checkout,
            } if checkout.is_empty() => WorkspacePath::InRepository(directory),
            CheckoutBeforeStep::ProjectRepository {
                directory: checkout,
            } => {
                if directory == checkout {
                    WorkspacePath::InRepository(String::new())
                } else {
                    directory
                        .strip_prefix(&checkout)
                        .and_then(|rest| rest.strip_prefix('/'))
                        .map_or(WorkspacePath::Undetermined, |rest| {
                            WorkspacePath::InRepository(rest.to_owned())
                        })
                }
            }
            CheckoutBeforeStep::Undetermined => WorkspacePath::Undetermined,
        }
    }

    fn map_source(&self, directory: String) -> String {
        self.project
            .builder()
            .local_action_source(&directory)
            .map_or(directory, str::to_owned)
    }

    fn action_in(&mut self, directory: String) -> Result<RemoteOutcome<ActionId>, ResolutionError> {
        if let Some(action) = self.actions_by_directory.get(&directory) {
            return Ok(action.clone());
        }
        let declaration = match self.directory_spelling_in_repository(&directory) {
            DirectorySpellingInRepository::DiffersInCase { in_repository } => Ok(Err(
                ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase {
                    directory_in_repository: in_repository,
                },
            )),
            DirectorySpellingInRepository::Exact | DirectorySpellingInRepository::NotListed => {
                self.declaration_in(&directory)
            }
        };
        let action = match declaration? {
            Ok(declaration) => Ok(self
                .project
                .builder_mut()
                .add_action(Action {
                    identity: ActionIdentity::DirectoryInProject {
                        path: directory.clone(),
                    },
                    declaration,
                })
                .map_err(|error| ResolutionError::Project {
                    path: self.project.file_location(&directory),
                    error,
                })?),
            Err(unavailability) => Err(unavailability),
        };
        self.actions_by_directory.insert(directory, action.clone());
        Ok(action)
    }

    /// A host file system that ignores case finds a wrongly cased directory, so the spelling is
    /// compared through directory listings. A Linux runner fails such a step and a Windows runner
    /// runs it.
    fn directory_spelling_in_repository(&self, directory: &str) -> DirectorySpellingInRepository {
        let mut in_repository: Vec<String> = Vec::new();
        let mut differs_in_case = false;
        for segment in directory.split('/').filter(|segment| !segment.is_empty()) {
            let parent = self.project.file_location(&in_repository.join("/"));
            let Ok(entries) = self.file_system.read_directory(&parent) else {
                return DirectorySpellingInRepository::NotListed;
            };
            let directories: Vec<&str> = entries
                .iter()
                .filter(|entry| match entry.kind {
                    DirectoryEntryKind::Directory | DirectoryEntryKind::SymbolicLink => true,
                    DirectoryEntryKind::File | DirectoryEntryKind::Other => false,
                })
                .map(|entry| entry.name.as_str())
                .collect();
            let found = if directories.contains(&segment) {
                segment
            } else if let Some(spelled) = directories
                .iter()
                .find(|name| name.to_lowercase() == segment.to_lowercase())
            {
                differs_in_case = true;
                spelled
            } else {
                return DirectorySpellingInRepository::NotListed;
            };
            in_repository.push(found.to_owned());
        }
        if differs_in_case {
            DirectorySpellingInRepository::DiffersInCase {
                in_repository: in_repository.join("/"),
            }
        } else {
            DirectorySpellingInRepository::Exact
        }
    }

    fn declaration_in(
        &mut self,
        directory: &str,
    ) -> Result<RemoteOutcome<ActionDeclaration>, ResolutionError> {
        for name in ACTION_MANIFEST_NAMES {
            let path = joined(directory, name);
            if let Some(document) = self
                .project
                .document_at(&path)
                .filter(|document| document.kind == DocumentKind::ActionManifest)
            {
                return Ok(Ok(ActionDeclaration::ManifestFile {
                    manifest: document.id,
                }));
            }
            let text = match self.read_if_present(&path) {
                RepositoryFileRead::Text(text) => text,
                RepositoryFileRead::NoFile => continue,
                RepositoryFileRead::Unreadable(unavailability) => return Ok(Err(unavailability)),
            };
            let manifest = self
                .project
                .add_referenced_document(
                    &path,
                    text,
                    DocumentKind::ActionManifest,
                    DocumentRole::ActionManifestByFileName,
                )
                .map_err(|error| self.project_error(&path, error))?;
            self.project
                .builder_mut()
                .record_document_reached_only_through_calls(manifest);
            return Ok(Ok(ActionDeclaration::ManifestFile { manifest }));
        }
        for name in DOCKERFILE_NAMES {
            let path = joined(directory, name);
            let text = match self.read_if_present(&path) {
                RepositoryFileRead::Text(text) => text,
                RepositoryFileRead::NoFile => continue,
                RepositoryFileRead::Unreadable(unavailability) => return Ok(Err(unavailability)),
            };
            let dockerfile = self
                .project
                .add_referenced_source(&path, text)
                .map_err(|error| self.project_error(&path, error))?;
            return Ok(Ok(ActionDeclaration::DockerfileWithoutManifest {
                dockerfile,
            }));
        }
        Ok(Err(self.absent_local_file()))
    }

    fn local_workflow(
        &mut self,
        path: &str,
    ) -> Result<RemoteOutcome<Option<UsesResolution>>, ResolutionError> {
        if let Some(document) = self.project.document_at(path) {
            return Ok(Ok((document.kind == DocumentKind::Workflow)
                .then_some(UsesResolution::ReusableWorkflow(document.id))));
        }
        let text = match self.read_if_present(path) {
            RepositoryFileRead::Text(text) => text,
            RepositoryFileRead::NoFile => {
                return Ok(match self.project.builder().repository_file_scope() {
                    RepositoryFileScope::WholeRepository => {
                        Ok(Some(UsesResolution::LocalWorkflowFileMissing))
                    }
                    RepositoryFileScope::SuppliedFilesOnly => {
                        Err(ReferenceUnavailability::OutsideSuppliedFiles)
                    }
                });
            }
            RepositoryFileRead::Unreadable(unavailability) => return Ok(Err(unavailability)),
        };
        let workflow = self
            .project
            .add_referenced_document(
                path,
                text,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .map_err(|error| self.project_error(path, error))?;
        self.project
            .builder_mut()
            .record_document_reached_only_through_calls(workflow);
        Ok(Ok(Some(UsesResolution::ReusableWorkflow(workflow))))
    }

    fn lookup_revision(&mut self, revision: &RemoteRevision) -> RemoteOutcome<RevisionResolution> {
        let answer = self
            .commits
            .entry(revision.clone())
            .or_insert_with(|| self.remote.resolve_revision(revision))
            .clone()
            .map_err(unavailability_of)?;
        if let RevisionResolution::ServedFromCacheAfterRefetchFailed {
            refetch_failure, ..
        } = &answer
        {
            let repository = &revision.repository;
            self.record_cached_answer(
                format!(
                    "{}/{}@{}",
                    repository.owner, repository.name, revision.git_ref
                ),
                refetch_failure,
            );
        }
        Ok(answer)
    }

    fn commit_of(&mut self, revision: &RemoteRevision) -> RemoteOutcome<RemoteCommit> {
        let commit = match self.lookup_revision(revision)? {
            RevisionResolution::Commit(commit)
            | RevisionResolution::StaleCommitWhileOffline(commit)
            | RevisionResolution::ServedFromCacheAfterRefetchFailed {
                cached: CachedRevisionResolution::Commit(commit),
                ..
            } => commit,
            RevisionResolution::ServedFromCacheAfterRefetchFailed {
                cached: CachedRevisionResolution::RevisionNotFound,
                refetch_failure,
            } => return Err(unavailability_of(refetch_failure)),
            RevisionResolution::RevisionNotFound => {
                self.repository_head(&revision.repository)?;
                return Err(ReferenceUnavailability::RevisionNotFound);
            }
        };
        Ok(RemoteCommit {
            repository: revision.repository.clone(),
            commit,
        })
    }

    // GitHub also returns 404 for private repositories the caller cannot read.
    fn repository_head(&mut self, repository: &RemoteRepository) -> RemoteOutcome<CommitId> {
        match self.lookup_revision(&RemoteRevision {
            repository: repository.clone(),
            git_ref: "HEAD".to_owned(),
        })? {
            RevisionResolution::Commit(commit) => Ok(commit),
            RevisionResolution::RevisionNotFound => {
                Err(ReferenceUnavailability::RepositoryMissingOrInaccessible)
            }
            RevisionResolution::StaleCommitWhileOffline(_) => {
                Err(ReferenceUnavailability::StaleWhileOffline)
            }
            RevisionResolution::ServedFromCacheAfterRefetchFailed {
                refetch_failure, ..
            } => Err(unavailability_of(refetch_failure)),
        }
    }

    // Different refs may share a file cache entry but have different evidence for the commit.
    fn missing_file_at(
        &mut self,
        revision: &RemoteRevision,
        source: RevisionSource,
        missing: ReferenceUnavailability,
    ) -> ReferenceUnavailability {
        if let Some(answer) = self.answers_from_cache_for_site.first() {
            return ReferenceUnavailability::RetrievalFailed {
                detail: format!(
                    "could not refresh {} ({})",
                    answer.remote, answer.refetch_failure
                ),
            };
        }
        if matches!(
            self.commits.get(revision),
            Some(Ok(RevisionResolution::StaleCommitWhileOffline(_)))
        ) {
            return ReferenceUnavailability::StaleWhileOffline;
        }
        // Reading the declaring document already proved this commit exists.
        if matches!(source, RevisionSource::DeclaringDocument) {
            return missing;
        }
        // A named ref can outlive repository access in the cache.
        match self.repository_head(&revision.repository) {
            Ok(head) if CommitId::parse(&revision.git_ref).is_some_and(|pin| pin != head) => {
                ReferenceUnavailability::PinnedCommitOrFileMissing
            }
            Ok(_) => missing,
            Err(reason) => reason,
        }
    }

    fn fetch_remote_file(
        &mut self,
        committed: &CommittedFileLocation,
    ) -> Result<FetchedRemoteFile, RemoteRetrievalFailure> {
        Ok(match self.remote.fetch_file(committed)? {
            RemoteFileContent::Found(text) => FetchedRemoteFile::Found(text),
            RemoteFileContent::NotFound => FetchedRemoteFile::NotFound,
            RemoteFileContent::CachedNotFoundAfterFailedRefetch { refetch_failure } => {
                self.record_cached_answer(committed.to_string(), &refetch_failure);
                FetchedRemoteFile::NotFound
            }
        })
    }

    fn record_cached_answer(&mut self, remote: String, refetch_failure: &RemoteRetrievalFailure) {
        self.answers_from_cache_for_site.push(AnswerFromCache {
            remote,
            refetch_failure: refetch_failure.to_string(),
        });
    }

    fn remembered<T: Clone>(
        &self,
        outcome: &RemoteOutcome<T>,
        first_answer: usize,
    ) -> Remembered<T> {
        Remembered {
            outcome: outcome.clone(),
            answers_from_cache: self.answers_from_cache_for_site[first_answer..].to_vec(),
        }
    }

    fn remote_action(
        &mut self,
        directory: RemoteActionDirectory,
        source: RevisionSource,
    ) -> Result<RemoteOutcome<ActionId>, ResolutionError> {
        let commit = match self.commit_of(&directory.revision) {
            Ok(commit) => commit,
            Err(unavailability) => return Ok(Err(unavailability)),
        };
        let key = (commit, directory.directory.clone());
        let outcome = if let Some(remembered) = self.remote_actions.get(&key) {
            self.answers_from_cache_for_site
                .extend(remembered.answers_from_cache.iter().cloned());
            remembered.outcome.clone()
        } else {
            let first_answer = self.answers_from_cache_for_site.len();
            let outcome = self.fetch_remote_action(&directory, &key.0)?;
            let remembered = self.remembered(&outcome, first_answer);
            self.remote_actions.insert(key, remembered);
            outcome
        };
        Ok(outcome.and_then(|action| {
            action.ok_or_else(|| {
                self.missing_file_at(
                    &directory.revision,
                    source,
                    ReferenceUnavailability::ActionFilesMissing,
                )
            })
        }))
    }

    fn fetch_remote_action(
        &mut self,
        directory: &RemoteActionDirectory,
        commit: &RemoteCommit,
    ) -> Result<RemoteOutcome<Option<ActionId>>, ResolutionError> {
        let mut declaration = None;
        let mut absent = Ok(None);
        for name in ACTION_MANIFEST_NAMES {
            let location = RemoteFileLocation {
                revision: directory.revision.clone(),
                path: joined(&directory.directory, name),
            };
            let committed = CommittedFileLocation {
                commit: commit.clone(),
                path: location.path.clone(),
            };
            match self.fetch_remote_file(&committed) {
                Ok(FetchedRemoteFile::Found(text)) => {
                    let manifest = self
                        .project
                        .builder_mut()
                        .add_remote_document(
                            &location,
                            text,
                            DocumentKind::ActionManifest,
                            DocumentRole::ActionReferencedByUses,
                        )
                        .map_err(|error| self.remote_error(&location, error))?;
                    declaration = Some(ActionDeclaration::ManifestFile { manifest });
                    break;
                }
                Ok(FetchedRemoteFile::NotFound) => {}
                Err(RemoteRetrievalFailure::StaleWhileOffline) => {
                    absent = Err(ReferenceUnavailability::StaleWhileOffline);
                }
                Err(failure) => return Ok(Err(unavailability_of(failure))),
            }
        }
        if declaration.is_none() {
            for name in DOCKERFILE_NAMES {
                let location = RemoteFileLocation {
                    revision: directory.revision.clone(),
                    path: joined(&directory.directory, name),
                };
                let committed = CommittedFileLocation {
                    commit: commit.clone(),
                    path: location.path.clone(),
                };
                match self.fetch_remote_file(&committed) {
                    Ok(FetchedRemoteFile::Found(text)) => {
                        let dockerfile = self
                            .project
                            .builder_mut()
                            .add_source(location.to_string(), text)
                            .map_err(|error| self.remote_error(&location, error))?;
                        declaration =
                            Some(ActionDeclaration::DockerfileWithoutManifest { dockerfile });
                        break;
                    }
                    Ok(FetchedRemoteFile::NotFound) => {}
                    Err(RemoteRetrievalFailure::StaleWhileOffline) => {
                        absent = Err(ReferenceUnavailability::StaleWhileOffline);
                    }
                    Err(failure) => return Ok(Err(unavailability_of(failure))),
                }
            }
        }
        let Some(declaration) = declaration else {
            return Ok(absent);
        };
        let repository = &directory.revision.repository;
        let action = self
            .project
            .builder_mut()
            .add_action(Action {
                identity: ActionIdentity::Repository(RepositoryReference {
                    host: ActionHost::DefaultHost,
                    owner: repository.owner.clone(),
                    repository: repository.name.clone(),
                    subpath: (!directory.directory.is_empty()).then(|| directory.directory.clone()),
                    git_ref: Some(directory.revision.git_ref.clone()),
                }),
                declaration,
            })
            .map_err(|error| ResolutionError::Project {
                path: self.project.root().to_path_buf(),
                error,
            })?;
        Ok(Ok(Some(action)))
    }

    fn remote_workflow(
        &mut self,
        location: RemoteFileLocation,
        source: RevisionSource,
    ) -> Result<RemoteOutcome<DocumentId>, ResolutionError> {
        let commit = match self.commit_of(&location.revision) {
            Ok(commit) => commit,
            Err(unavailability) => return Ok(Err(unavailability)),
        };
        let committed = CommittedFileLocation {
            commit,
            path: location.path.clone(),
        };
        let outcome = if let Some(remembered) = self.remote_workflows.get(&committed) {
            let remembered = remembered.clone();
            self.answers_from_cache_for_site
                .extend(remembered.answers_from_cache);
            remembered.outcome
        } else {
            let first_answer = self.answers_from_cache_for_site.len();
            let outcome = match self.fetch_remote_file(&committed) {
                Ok(FetchedRemoteFile::Found(text)) => {
                    let workflow = self
                        .project
                        .builder_mut()
                        .add_remote_document(
                            &location,
                            text,
                            DocumentKind::Workflow,
                            DocumentRole::ReusableWorkflowReferencedByUses,
                        )
                        .map_err(|error| self.remote_error(&location, error))?;
                    Ok(Some(workflow))
                }
                Ok(FetchedRemoteFile::NotFound) => Ok(None),
                Err(failure) => Err(unavailability_of(failure)),
            };
            let remembered = self.remembered(&outcome, first_answer);
            self.remote_workflows.insert(committed, remembered);
            outcome
        };
        Ok(outcome.and_then(|workflow| {
            workflow.ok_or_else(|| {
                self.missing_file_at(
                    &location.revision,
                    source,
                    ReferenceUnavailability::WorkflowFileMissing,
                )
            })
        }))
    }

    fn container_action(&mut self, image: &str) -> RemoteOutcome<ActionId> {
        if let Some(action) = self.container_actions.get(image) {
            return Ok(*action);
        }
        let action = self
            .project
            .builder_mut()
            .add_action(Action {
                identity: ActionIdentity::ContainerImage {
                    image: image.to_owned(),
                },
                declaration: ActionDeclaration::ContainerImageInUses {
                    image: image.to_owned(),
                },
            })
            .map_err(|error| ReferenceUnavailability::RetrievalFailed {
                detail: error.to_string(),
            })?;
        self.container_actions.insert(image.to_owned(), action);
        Ok(action)
    }

    fn read_if_present(&self, repository_path: &str) -> RepositoryFileRead {
        match self
            .file_system
            .read_text_file(&self.project.file_location(repository_path))
        {
            Ok(text) => RepositoryFileRead::Text(text),
            Err(error) => match error.failure {
                FileSystemFailure::Io(
                    io::ErrorKind::NotFound
                    | io::ErrorKind::IsADirectory
                    | io::ErrorKind::NotADirectory
                    | io::ErrorKind::InvalidInput
                    | io::ErrorKind::InvalidFilename,
                ) => RepositoryFileRead::NoFile,
                FileSystemFailure::Io(_)
                | FileSystemFailure::TextIsNotUtf8
                | FileSystemFailure::EntryNameIsNotUtf8 => {
                    RepositoryFileRead::Unreadable(ReferenceUnavailability::LocalFileUnreadable {
                        detail: error.to_string(),
                    })
                }
            },
        }
    }

    fn project_error(&self, repository_path: &str, error: ProjectBuilderError) -> ResolutionError {
        ResolutionError::Project {
            path: self.project.file_location(repository_path),
            error,
        }
    }

    fn remote_error(
        &self,
        location: &RemoteFileLocation,
        error: ProjectBuilderError,
    ) -> ResolutionError {
        ResolutionError::Project {
            path: PathBuf::from(location.to_string()),
            error,
        }
    }
}

fn remote_action_directory(
    reference: &RepositoryReference,
) -> RemoteOutcome<Option<RemoteActionDirectory>> {
    let ActionHost::DefaultHost = reference.host else {
        return Err(ReferenceUnavailability::HostNotSupported);
    };
    let Some(git_ref) = &reference.git_ref else {
        return Ok(None);
    };
    let Some(directory) = repository_path(reference.subpath.as_deref().unwrap_or_default()) else {
        return Ok(None);
    };
    Ok(Some(RemoteActionDirectory {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: reference.owner.clone(),
                name: reference.repository.clone(),
            },
            git_ref: git_ref.clone(),
        },
        directory,
    }))
}

fn unavailability_of(failure: RemoteRetrievalFailure) -> ReferenceUnavailability {
    match failure {
        RemoteRetrievalFailure::NotCachedWhileOffline => {
            ReferenceUnavailability::NotCachedWhileOffline
        }
        RemoteRetrievalFailure::StaleWhileOffline => ReferenceUnavailability::StaleWhileOffline,
        other @ RemoteRetrievalFailure::Transport { .. }
        | other @ RemoteRetrievalFailure::UnexpectedStatus { .. }
        | other @ RemoteRetrievalFailure::UnexpectedMediaType { .. }
        | other @ RemoteRetrievalFailure::ResponseExceedsLimit
        | other @ RemoteRetrievalFailure::TextIsNotUtf8
        | other @ RemoteRetrievalFailure::AnswerIsNotACommitId
        | other @ RemoteRetrievalFailure::Cache { .. } => {
            ReferenceUnavailability::RetrievalFailed {
                detail: other.to_string(),
            }
        }
    }
}

/// GitHub rejects a workflow file with a local call of a file outside `.github/workflows` or in a
/// directory below it: runs 49587866553 and 49590188473.
fn reachable_workflow_file(reference_path: &str) -> Option<&str> {
    matches!(
        classify_discovered_file(reference_path),
        Some((
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory
        ))
    )
    .then_some(reference_path)
}

fn repository_path(reference_path: &str) -> Option<String> {
    repository_path_in_action_directory("action.yml", reference_path)
}

enum WorkspacePath {
    InRepository(String),
    LeavesRepository,
    Undetermined,
}

enum DirectorySpellingInRepository {
    Exact,
    DiffersInCase { in_repository: String },
    NotListed,
}

fn joined(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_paths_normalize_inside_repository() {
        similar_asserts::assert_eq!(
            actual: repository_path("actions/setup/"),
            expected: Some("actions/setup".to_owned())
        );
        similar_asserts::assert_eq!(actual: repository_path("./a/./b//c"), expected: Some("a/b/c".to_owned()));
        similar_asserts::assert_eq!(actual: repository_path("a/../b"), expected: Some("b".to_owned()));
        similar_asserts::assert_eq!(actual: repository_path(""), expected: Some(String::new()));
        similar_asserts::assert_eq!(actual: repository_path("../outside"), expected: None);
    }

    #[test]
    fn local_call_reaches_only_yaml_files_directly_in_workflows_directory() {
        let reached: Vec<(&str, Option<&str>)> = [
            ".github/workflows/build.yml",
            ".github/workflows/build.yaml",
            ".github/workflows/nested/build.yml",
            ".github/workflows/build.txt",
            ".github/workflows/../workflows/build.yml",
            "reusable/build.yml",
            "build.yml",
        ]
        .into_iter()
        .map(|path| (path, reachable_workflow_file(path)))
        .collect();
        similar_asserts::assert_eq!(
            actual: reached,
            expected: [
                (
                    ".github/workflows/build.yml",
                    Some(".github/workflows/build.yml")
                ),
                (
                    ".github/workflows/build.yaml",
                    Some(".github/workflows/build.yaml")
                ),
                (".github/workflows/nested/build.yml", None),
                (".github/workflows/build.txt", None),
                (".github/workflows/../workflows/build.yml", None),
                ("reusable/build.yml", None),
                ("build.yml", None),
            ]
        );
    }

    #[test]
    fn joined_paths_omit_root_directory() {
        similar_asserts::assert_eq!(actual: joined("", "action.yml"), expected: "action.yml");
        similar_asserts::assert_eq!(actual: joined("a/b", "action.yml"), expected: "a/b/action.yml");
    }
}
