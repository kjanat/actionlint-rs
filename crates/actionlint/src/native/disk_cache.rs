use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use crate::host::BearerToken;
use crate::host::CachedRevisionResolution;
use crate::host::CommitId;
use crate::host::CommittedFileLocation;
use crate::host::NamedReferenceFreshness;
use crate::host::NetworkAccess;
use crate::host::RemoteFileCachePolicy;
use crate::host::RemoteFileContent;
use crate::host::RemoteRepositoryFiles;
use crate::host::RemoteRetrievalFailure;
use crate::host::RevisionResolution;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRevision;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::Digest;
use sha2::Sha256;

use crate::native::atomic_write::AtomicFileWriteOptions;
use crate::native::atomic_write::TemporaryFileNaming;
use crate::native::atomic_write::write_file_atomically;
use crate::native::clock::Clock;

const CACHE_FORMAT_DIRECTORY: &str = "remote-repository-files-v3";
const KEY_SEPARATOR: &str = "\u{0}";
const ENTRY_WRITE_OPTIONS: AtomicFileWriteOptions<'static> = AtomicFileWriteOptions {
    unix_mode_of_new_directories: 0o777,
    temporary_file_naming: TemporaryFileNaming::AfterTarget,
};

pub struct CachedRemoteRepositoryFiles<Upstream: RemoteRepositoryFiles, SystemTimeSource: Clock> {
    upstream: Upstream,
    clock: SystemTimeSource,
    directory: PathBuf,
    policy: RemoteFileCachePolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RevisionKey {
    host: String,
    owner: String,
    repository: String,
    git_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileKey {
    host: String,
    owner: String,
    repository: String,
    commit: String,
    path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
struct CachedCommitId(CommitId);

impl TryFrom<String> for CachedCommitId {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        CommitId::parse(&text)
            .map(Self)
            .ok_or_else(|| format!("expected a full commit id, found {text}"))
    }
}

impl From<CachedCommitId> for String {
    fn from(commit: CachedCommitId) -> Self {
        commit.0.as_str().to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum CachedRevision {
    Commit { commit: CachedCommitId },
    // Older "revision-not-found" entries include arbitrary HTTP 422 responses.
    MissingRevision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum CachedContent {
    Found { text: String },
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CacheEntry<Key, Content> {
    key: Key,
    retrieved_at_unix_seconds: u64,
    content: Content,
}

trait CacheRecord: Serialize + DeserializeOwned + Clone {
    type Key: Serialize + DeserializeOwned + PartialEq;

    fn identity(key: &Self::Key) -> String;

    fn is_immutable(&self) -> bool;

    fn refresh_when_online(&self, _key: &Self::Key) -> bool {
        false
    }
}

impl CacheRecord for CachedRevision {
    type Key = RevisionKey;

    fn identity(key: &RevisionKey) -> String {
        [
            "revision",
            &key.host,
            &key.owner,
            &key.repository,
            &key.git_ref,
        ]
        .join(KEY_SEPARATOR)
    }

    fn is_immutable(&self) -> bool {
        false
    }

    fn refresh_when_online(&self, key: &Self::Key) -> bool {
        // The resolver shares one HEAD lookup per analysis. A previous check's access
        // cannot establish that the current credentials can still read the repository.
        key.git_ref == "HEAD" && matches!(self, Self::Commit { .. })
    }
}

impl CacheRecord for CachedContent {
    type Key = FileKey;

    fn identity(key: &FileKey) -> String {
        [
            "file",
            &key.host,
            &key.owner,
            &key.repository,
            &key.commit,
            &key.path,
        ]
        .join(KEY_SEPARATOR)
    }

    fn is_immutable(&self) -> bool {
        matches!(self, Self::Found { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryFreshness {
    Immutable,
    Fresh,
    Stale,
}

fn cache_key(identity: &str) -> String {
    Sha256::digest(identity.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl<Upstream: RemoteRepositoryFiles, SystemTimeSource: Clock>
    CachedRemoteRepositoryFiles<Upstream, SystemTimeSource>
{
    pub fn new(
        upstream: Upstream,
        clock: SystemTimeSource,
        directory: &Path,
        policy: RemoteFileCachePolicy,
    ) -> Self {
        Self::for_token(upstream, clock, directory, policy, None)
    }

    /// GitHub hides private repositories behind 404 responses. Reuse an answer only with
    /// the credentials that obtained it, including when the check runs offline.
    pub fn for_token(
        upstream: Upstream,
        clock: SystemTimeSource,
        directory: &Path,
        policy: RemoteFileCachePolicy,
        token: Option<&BearerToken>,
    ) -> Self {
        let scope = match token {
            None => "anonymous".to_owned(),
            Some(token) => cache_key(token.reveal()),
        };
        Self {
            upstream,
            clock,
            directory: directory.join(CACHE_FORMAT_DIRECTORY).join(scope),
            policy,
        }
    }

    pub fn upstream(&self) -> &Upstream {
        &self.upstream
    }

    // A previous successful HEAD lookup cannot establish access after a new 404.
    fn invalidate_access_proof(
        &self,
        repository: &RemoteRepository,
    ) -> Result<(), RemoteRetrievalFailure> {
        let (host, owner, repository) = repository_key_of(repository);
        let key = RevisionKey {
            host,
            owner,
            repository,
            git_ref: "HEAD".to_owned(),
        };
        let path = self.entry_path::<CachedRevision>(&key);
        if let Some(entry) = self.read_entry::<CachedRevision>(&path, &key)
            && matches!(entry.content, CachedRevision::Commit { .. })
            && self.freshness_of(&entry) == EntryFreshness::Fresh
        {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(cache_failure(&error)),
            }
        }
        Ok(())
    }

    fn entry_path<Record: CacheRecord>(&self, key: &Record::Key) -> PathBuf {
        let name = cache_key(&Record::identity(key));
        self.directory
            .join(name.get(..2).unwrap_or_default())
            .join(format!("{name}.json"))
    }

    fn read_entry<Record: CacheRecord>(
        &self,
        path: &Path,
        key: &Record::Key,
    ) -> Option<CacheEntry<Record::Key, Record>> {
        let text = fs::read_to_string(path).ok()?;
        serde_json::from_str::<CacheEntry<Record::Key, Record>>(&text)
            .ok()
            .filter(|entry| entry.key == *key)
    }

    fn freshness_of<Record: CacheRecord>(
        &self,
        entry: &CacheEntry<Record::Key, Record>,
    ) -> EntryFreshness {
        if entry.content.is_immutable() {
            return EntryFreshness::Immutable;
        }
        let NamedReferenceFreshness::RefetchAfter(maximum_age) =
            self.policy.named_reference_freshness;
        let age = self
            .clock
            .now()
            .duration_since(UNIX_EPOCH + Duration::from_secs(entry.retrieved_at_unix_seconds))
            .unwrap_or(Duration::ZERO);
        if age <= maximum_age {
            EntryFreshness::Fresh
        } else {
            EntryFreshness::Stale
        }
    }

    fn write_entry<Record: CacheRecord>(
        &self,
        path: &Path,
        entry: &CacheEntry<Record::Key, Record>,
    ) -> Result<(), RemoteRetrievalFailure> {
        let text = serde_json::to_string(entry).map_err(|error| cache_failure(&error))?;
        write_file_atomically(path, &text, ENTRY_WRITE_OPTIONS)
            .map_err(|error| cache_failure(&error))
    }

    fn cached<Record: CacheRecord>(
        &self,
        key: Record::Key,
        fetch: impl FnOnce() -> Result<CacheAnswer<Record>, RemoteRetrievalFailure>,
    ) -> Result<CacheAnswer<Record>, RemoteRetrievalFailure> {
        let path = self.entry_path::<Record>(&key);
        let cached = self.read_entry::<Record>(&path, &key);
        let freshness = cached.as_ref().map(|entry| self.freshness_of(entry));
        match (cached, freshness, self.policy.network_access) {
            (Some(entry), Some(EntryFreshness::Immutable | EntryFreshness::Fresh), access)
                if access == NetworkAccess::Offline || !entry.content.refresh_when_online(&key) =>
            {
                Ok(CacheAnswer::Current(entry.content))
            }
            (Some(entry), _, NetworkAccess::Offline) => {
                Ok(CacheAnswer::StaleWhileOffline(entry.content))
            }
            (None, _, NetworkAccess::Offline) => Err(RemoteRetrievalFailure::NotCachedWhileOffline),
            (stale, _, NetworkAccess::Online) => match fetch() {
                Ok(CacheAnswer::Current(content)) => {
                    let entry = CacheEntry {
                        key,
                        retrieved_at_unix_seconds: unix_seconds(self.clock.now()),
                        content,
                    };
                    self.write_entry(&path, &entry)?;
                    Ok(CacheAnswer::Current(entry.content))
                }
                Ok(stale) => Ok(stale),
                Err(refetch_failure) => match stale {
                    Some(entry) => Ok(CacheAnswer::ServedAfterRefetchFailure {
                        content: entry.content,
                        refetch_failure,
                    }),
                    None => Err(refetch_failure),
                },
            },
        }
    }
}

enum CacheAnswer<Record> {
    Current(Record),
    StaleWhileOffline(Record),
    ServedAfterRefetchFailure {
        content: Record,
        refetch_failure: RemoteRetrievalFailure,
    },
}

impl<Upstream: RemoteRepositoryFiles, SystemTimeSource: Clock> RemoteRepositoryFiles
    for CachedRemoteRepositoryFiles<Upstream, SystemTimeSource>
{
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        if let Some(commit) = CommitId::parse(&revision.git_ref) {
            return Ok(RevisionResolution::Commit(commit));
        }
        let (host, owner, repository) = repository_key_of(&revision.repository);
        let key = RevisionKey {
            host,
            owner,
            repository,
            git_ref: revision.git_ref.clone(),
        };
        let answer = self.cached(key, || {
            let resolution = self.upstream.resolve_revision(revision)?;
            if matches!(resolution, RevisionResolution::RevisionNotFound)
                && revision.git_ref != "HEAD"
            {
                self.invalidate_access_proof(&revision.repository)?;
            }
            Ok(match resolution {
                RevisionResolution::Commit(commit) => {
                    CacheAnswer::Current(CachedRevision::Commit {
                        commit: CachedCommitId(commit),
                    })
                }
                RevisionResolution::RevisionNotFound => {
                    CacheAnswer::Current(CachedRevision::MissingRevision)
                }
                RevisionResolution::StaleCommitWhileOffline(commit) => {
                    CacheAnswer::StaleWhileOffline(CachedRevision::Commit {
                        commit: CachedCommitId(commit),
                    })
                }
                RevisionResolution::ServedFromCacheAfterRefetchFailed {
                    cached,
                    refetch_failure,
                } => CacheAnswer::ServedAfterRefetchFailure {
                    content: match cached {
                        CachedRevisionResolution::Commit(commit) => CachedRevision::Commit {
                            commit: CachedCommitId(commit),
                        },
                        CachedRevisionResolution::RevisionNotFound => {
                            CachedRevision::MissingRevision
                        }
                    },
                    refetch_failure,
                },
            })
        })?;
        let cached_resolution = |revision: CachedRevision| match revision {
            CachedRevision::Commit { commit } => CachedRevisionResolution::Commit(commit.0),
            CachedRevision::MissingRevision => CachedRevisionResolution::RevisionNotFound,
        };
        Ok(match answer {
            CacheAnswer::StaleWhileOffline(CachedRevision::Commit { commit }) => {
                RevisionResolution::StaleCommitWhileOffline(commit.0)
            }
            CacheAnswer::StaleWhileOffline(CachedRevision::MissingRevision) => {
                return Err(RemoteRetrievalFailure::StaleWhileOffline);
            }
            CacheAnswer::Current(revision) => match cached_resolution(revision) {
                CachedRevisionResolution::Commit(commit) => RevisionResolution::Commit(commit),
                CachedRevisionResolution::RevisionNotFound => RevisionResolution::RevisionNotFound,
            },
            CacheAnswer::ServedAfterRefetchFailure {
                content,
                refetch_failure,
            } => RevisionResolution::ServedFromCacheAfterRefetchFailed {
                cached: cached_resolution(content),
                refetch_failure,
            },
        })
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        let (host, owner, repository) = repository_key_of(&location.commit.repository);
        let key = FileKey {
            host,
            owner,
            repository,
            commit: location.commit.commit.as_str().to_owned(),
            path: location.path.clone(),
        };
        let answer = self.cached(key, || {
            let content = self.upstream.fetch_file(location)?;
            Ok(match content {
                RemoteFileContent::Found(text) => {
                    CacheAnswer::Current(CachedContent::Found { text })
                }
                RemoteFileContent::NotFound => {
                    self.invalidate_access_proof(&location.commit.repository)?;
                    CacheAnswer::Current(CachedContent::NotFound)
                }
                RemoteFileContent::CachedNotFoundAfterFailedRefetch { refetch_failure } => {
                    CacheAnswer::ServedAfterRefetchFailure {
                        content: CachedContent::NotFound,
                        refetch_failure,
                    }
                }
            })
        })?;
        Ok(match answer {
            CacheAnswer::Current(CachedContent::Found { text })
            | CacheAnswer::StaleWhileOffline(CachedContent::Found { text })
            | CacheAnswer::ServedAfterRefetchFailure {
                content: CachedContent::Found { text },
                ..
            } => RemoteFileContent::Found(text),
            CacheAnswer::Current(CachedContent::NotFound) => RemoteFileContent::NotFound,
            CacheAnswer::StaleWhileOffline(CachedContent::NotFound) => {
                return Err(RemoteRetrievalFailure::StaleWhileOffline);
            }
            CacheAnswer::ServedAfterRefetchFailure {
                content: CachedContent::NotFound,
                refetch_failure,
            } => RemoteFileContent::CachedNotFoundAfterFailedRefetch { refetch_failure },
        })
    }
}

fn repository_key_of(repository: &RemoteRepository) -> (String, String, String) {
    (
        repository.host.name().to_owned(),
        repository.owner.to_ascii_lowercase(),
        repository.name.to_ascii_lowercase(),
    )
}

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn cache_failure(error: &dyn std::fmt::Display) -> RemoteRetrievalFailure {
    RemoteRetrievalFailure::Cache {
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn times_before_epoch_count_as_zero_seconds() {
        similar_asserts::assert_eq!(actual: unix_seconds(UNIX_EPOCH - Duration::from_secs(5)), expected: 0);
        similar_asserts::assert_eq!(actual: unix_seconds(UNIX_EPOCH + Duration::from_secs(5)), expected: 5);
    }

    #[test]
    fn input_output_errors_become_cache_failures() {
        let error = io::Error::new(io::ErrorKind::PermissionDenied, "denied");
        similar_asserts::assert_eq!(
            actual: cache_failure(&error),
            expected: RemoteRetrievalFailure::Cache {
                detail: "denied".to_owned()
            }
        );
    }
}
