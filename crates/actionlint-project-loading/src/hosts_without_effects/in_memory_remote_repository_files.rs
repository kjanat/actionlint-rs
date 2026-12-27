use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::host_ports::CommitId;
use crate::host_ports::CommittedFileLocation;
use crate::host_ports::RemoteFileContent;
use crate::host_ports::RemoteRepositoryFiles;
use crate::host_ports::RemoteRetrievalFailure;
use crate::host_ports::RevisionResolution;
use actionlint_project_model::RemoteFileLocation;
use actionlint_project_model::RemoteRepository;
use actionlint_project_model::RemoteRevision;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct StoredRepositoryKey {
    host: &'static str,
    owner: String,
    repository: String,
}

impl StoredRepositoryKey {
    fn of(repository: &RemoteRepository) -> Self {
        Self {
            host: repository.host.name(),
            owner: repository.owner.to_ascii_lowercase(),
            repository: repository.name.to_ascii_lowercase(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StoredAnswer {
    File(String),
    Failure(RemoteRetrievalFailure),
}

#[derive(Debug, Default)]
pub struct InMemoryRemoteRepositoryFiles {
    revisions: BTreeMap<(StoredRepositoryKey, String), CommitId>,
    answers: BTreeMap<(StoredRepositoryKey, CommitId, String), StoredAnswer>,
    resolutions: RefCell<Vec<RemoteRevision>>,
    fetches: RefCell<Vec<RemoteFileLocation>>,
}

impl InMemoryRemoteRepositoryFiles {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_revision(mut self, revision: &RemoteRevision, commit: CommitId) -> Self {
        self.revisions.insert(
            (
                StoredRepositoryKey::of(&revision.repository),
                revision.git_ref.clone(),
            ),
            commit,
        );
        self
    }

    pub fn with_file(self, location: &RemoteFileLocation, text: impl Into<String>) -> Self {
        self.with_answer(location, StoredAnswer::File(text.into()))
    }

    pub fn with_failure(
        self,
        location: &RemoteFileLocation,
        failure: RemoteRetrievalFailure,
    ) -> Self {
        self.with_answer(location, StoredAnswer::Failure(failure))
    }

    pub fn with_file_at_commit(
        mut self,
        location: &CommittedFileLocation,
        text: impl Into<String>,
    ) -> Self {
        self.answers.insert(
            (
                StoredRepositoryKey::of(&location.commit.repository),
                location.commit.commit.clone(),
                location.path.clone(),
            ),
            StoredAnswer::File(text.into()),
        );
        self
    }

    pub fn resolutions(&self) -> Vec<RemoteRevision> {
        self.resolutions.borrow().clone()
    }

    pub fn fetches(&self) -> Vec<RemoteFileLocation> {
        self.fetches.borrow().clone()
    }

    fn with_answer(mut self, location: &RemoteFileLocation, answer: StoredAnswer) -> Self {
        let repository = StoredRepositoryKey::of(&location.revision.repository);
        let git_ref = location.revision.git_ref.clone();
        let next_commit = self.revisions.len() + 1;
        let commit = self
            .revisions
            .entry((repository.clone(), git_ref))
            .or_insert_with(|| {
                CommitId::parse(&location.revision.git_ref)
                    .unwrap_or_else(|| CommitId::numbered(next_commit))
            })
            .clone();
        self.answers
            .insert((repository, commit, location.path.clone()), answer);
        self
    }

    fn named_location(&self, location: &CommittedFileLocation) -> RemoteFileLocation {
        let repository = StoredRepositoryKey::of(&location.commit.repository);
        let git_ref = self
            .revisions
            .iter()
            .find(|((stored, _), commit)| {
                *stored == repository && **commit == location.commit.commit
            })
            .map_or_else(
                || location.commit.commit.as_str().to_owned(),
                |((_, git_ref), _)| git_ref.clone(),
            );
        RemoteFileLocation {
            revision: RemoteRevision {
                repository: location.commit.repository.clone(),
                git_ref,
            },
            path: location.path.clone(),
        }
    }
}

impl RemoteRepositoryFiles for InMemoryRemoteRepositoryFiles {
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        self.resolutions.borrow_mut().push(revision.clone());
        let stored = self.revisions.get(&(
            StoredRepositoryKey::of(&revision.repository),
            revision.git_ref.clone(),
        ));
        Ok(stored
            .cloned()
            .or_else(|| CommitId::parse(&revision.git_ref))
            .map_or(
                RevisionResolution::RevisionNotFound,
                RevisionResolution::Commit,
            ))
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        self.fetches
            .borrow_mut()
            .push(self.named_location(location));
        let key = (
            StoredRepositoryKey::of(&location.commit.repository),
            location.commit.commit.clone(),
            location.path.clone(),
        );
        match self.answers.get(&key) {
            Some(StoredAnswer::File(text)) => Ok(RemoteFileContent::Found(text.clone())),
            Some(StoredAnswer::Failure(failure)) => Err(failure.clone()),
            None => Ok(RemoteFileContent::NotFound),
        }
    }
}
