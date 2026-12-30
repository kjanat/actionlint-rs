use crate::uses_sites::UsesSiteId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceUnavailability {
    NothingFoundAtReference,
    RepositoryMissingOrInaccessible,
    OutsideSuppliedFiles,
    NotCachedWhileOffline,
    RetrievalFailed { detail: String },
    LocalFileUnreadable { detail: String },
    LocalDirectoryMatchesOnlyWithoutCase { directory_in_repository: String },
    HostNotSupported,
    PathLeavesTheRepository,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CachedAnswerAfterRefetchFailure {
    pub site: UsesSiteId,
    pub remote: String,
    pub refetch_failure: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnavailableReference {
    pub site: UsesSiteId,
    pub reference: String,
    pub reason: ReferenceUnavailability,
}
