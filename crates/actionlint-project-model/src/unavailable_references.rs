use crate::uses_sites::UsesLocation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceUnavailability {
    NothingFoundAtReference,
    NotCachedWhileOffline,
    RetrievalFailed { detail: String },
    HostNotSupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnavailableReference {
    pub location: UsesLocation,
    pub reference: String,
    pub reason: ReferenceUnavailability,
}
