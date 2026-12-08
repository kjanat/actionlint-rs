use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::remote_repository_files::{
    RemoteFileContent, RemoteFileLocation, RemoteRepositoryFiles, RemoteRetrievalFailure,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct StoredFileKey {
    host: &'static str,
    owner: String,
    repository: String,
    git_ref: String,
    path: String,
}

impl StoredFileKey {
    fn of(location: &RemoteFileLocation) -> Self {
        let repository = &location.revision.repository;
        Self {
            host: repository.host.name(),
            owner: repository.owner.to_ascii_lowercase(),
            repository: repository.name.to_ascii_lowercase(),
            git_ref: location.revision.git_ref.clone(),
            path: location.path.clone(),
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
    answers: BTreeMap<StoredFileKey, StoredAnswer>,
    fetches: RefCell<Vec<RemoteFileLocation>>,
}

impl InMemoryRemoteRepositoryFiles {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_file(mut self, location: &RemoteFileLocation, text: impl Into<String>) -> Self {
        self.answers
            .insert(StoredFileKey::of(location), StoredAnswer::File(text.into()));
        self
    }

    pub fn with_failure(
        mut self,
        location: &RemoteFileLocation,
        failure: RemoteRetrievalFailure,
    ) -> Self {
        self.answers
            .insert(StoredFileKey::of(location), StoredAnswer::Failure(failure));
        self
    }

    pub fn fetches(&self) -> Vec<RemoteFileLocation> {
        self.fetches.borrow().clone()
    }
}

impl RemoteRepositoryFiles for InMemoryRemoteRepositoryFiles {
    fn fetch_file(
        &self,
        location: &RemoteFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        self.fetches.borrow_mut().push(location.clone());
        match self.answers.get(&StoredFileKey::of(location)) {
            Some(StoredAnswer::File(text)) => Ok(RemoteFileContent::Found(text.clone())),
            Some(StoredAnswer::Failure(failure)) => Err(failure.clone()),
            None => Ok(RemoteFileContent::NotFound),
        }
    }
}
