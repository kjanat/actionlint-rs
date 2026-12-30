use crate::uses_sites::UsesSiteId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceUnavailability {
    LocalActionMissing,
    /// The repository answered the access check, but the requested revision did not resolve.
    RevisionNotFound,
    ActionFilesMissing,
    WorkflowFileMissing,
    /// A full SHA bypasses the commit request. File misses alone cannot distinguish the two.
    PinnedCommitOrFileMissing,
    RepositoryMissingOrInaccessible,
    StaleWhileOffline,
    OutsideSuppliedFiles,
    NotCachedWhileOffline,
    RetrievalFailed {
        detail: String,
    },
    LocalFileUnreadable {
        detail: String,
    },
    LocalDirectoryMatchesOnlyWithoutCase {
        directory_in_repository: String,
    },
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
