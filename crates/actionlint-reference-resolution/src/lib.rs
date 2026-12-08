mod reference_resolver;
mod remote_file_cache;

pub use crate::reference_resolver::{ResolutionError, resolve_references};
pub use crate::remote_file_cache::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NamedReferenceFreshness,
    NetworkAccess, RemoteFileCachePolicy, default_cache_directory,
};
