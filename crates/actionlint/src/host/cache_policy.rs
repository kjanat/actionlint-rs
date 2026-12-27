use std::time::Duration;

const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

pub const DEFAULT_NAMED_REFERENCE_FRESHNESS: NamedReferenceFreshness =
    NamedReferenceFreshness::RefetchAfter(Duration::from_secs(SECONDS_PER_DAY));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkAccess {
    Online,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedReferenceFreshness {
    RefetchAfter(Duration),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteFileCachePolicy {
    pub network_access: NetworkAccess,
    pub named_reference_freshness: NamedReferenceFreshness,
}
