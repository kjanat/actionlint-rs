use crate::uses_sites::UsesSiteId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceUnavailability {
    NothingFoundAtReference,
    OutsideSuppliedFiles,
    NotCachedWhileOffline,
    RetrievalFailed { detail: String },
    HostNotSupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnavailableReference {
    pub site: UsesSiteId,
    pub reference: String,
    pub reason: ReferenceUnavailability,
}
