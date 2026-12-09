use crate::uses_sites::UsesSiteId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceUnavailability {
    NothingFoundAtReference,
    OutsideSuppliedFiles,
    NotCachedWhileOffline,
    RetrievalFailed { detail: String },
    HostNotSupported,
    PathLeavesTheRepository,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CachedAnswerAfterRefetchFailure {
    pub remote: String,
    pub refetch_failure: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnavailableReference {
    pub site: UsesSiteId,
    pub reference: String,
    pub reason: ReferenceUnavailability,
}
