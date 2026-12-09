use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use actionlint_host_interfaces::{
    Clock, CommitId, CommittedFileLocation, RemoteFileContent, RemoteRepository,
    RemoteRepositoryFiles, RemoteRetrievalFailure, RemoteRevision, RevisionResolution,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const CACHE_APPLICATION_DIRECTORY: &str = "actionlint";
const CACHE_FORMAT_DIRECTORY: &str = "remote-repository-files-v2";
const KEY_SEPARATOR: &str = "\u{0}";
const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

static TEMPORARY_FILES_WRITTEN: AtomicU64 = AtomicU64::new(0);

pub const DEFAULT_NAMED_REFERENCE_FRESHNESS: NamedReferenceFreshness =
    NamedReferenceFreshness::RefetchAfter(Duration::from_secs(SECONDS_PER_DAY));

pub fn default_cache_directory() -> Option<PathBuf> {
    dirs::cache_dir().map(|directory| directory.join(CACHE_APPLICATION_DIRECTORY))
}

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
    RevisionNotFound,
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

impl<Upstream: RemoteRepositoryFiles, SystemTimeSource: Clock>
    CachedRemoteRepositoryFiles<Upstream, SystemTimeSource>
{
    pub fn new(
        upstream: Upstream,
        clock: SystemTimeSource,
        directory: &Path,
        policy: RemoteFileCachePolicy,
    ) -> Self {
        Self {
            upstream,
            clock,
            directory: directory.join(CACHE_FORMAT_DIRECTORY),
            policy,
        }
    }

    pub fn upstream(&self) -> &Upstream {
        &self.upstream
    }

    fn entry_path<Record: CacheRecord>(&self, key: &Record::Key) -> PathBuf {
        let digest = Sha256::digest(Record::identity(key).as_bytes());
        let name: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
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
        let parent = path.parent().unwrap_or(&self.directory);
        fs::create_dir_all(parent).map_err(|error| cache_failure(&error))?;
        let temporary = path.with_extension(format!(
            "json.{}.{}.tmp",
            process::id(),
            TEMPORARY_FILES_WRITTEN.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&temporary, text).map_err(|error| cache_failure(&error))?;
        fs::rename(&temporary, path).map_err(|error| {
            let _ = fs::remove_file(&temporary);
            cache_failure(&error)
        })
    }

    fn cached<Record: CacheRecord>(
        &self,
        key: Record::Key,
        fetch: impl FnOnce() -> Result<Record, RemoteRetrievalFailure>,
    ) -> Result<Record, RemoteRetrievalFailure> {
        let path = self.entry_path::<Record>(&key);
        let cached = self.read_entry::<Record>(&path, &key);
        let freshness = cached.as_ref().map(|entry| self.freshness_of(entry));
        match (cached, freshness, self.policy.network_access) {
            (Some(entry), Some(EntryFreshness::Immutable | EntryFreshness::Fresh), _)
            | (Some(entry), _, NetworkAccess::Offline) => Ok(entry.content),
            (None, _, NetworkAccess::Offline) => Err(RemoteRetrievalFailure::NotCachedWhileOffline),
            (stale, _, NetworkAccess::Online) => match fetch() {
                Ok(content) => {
                    let entry = CacheEntry {
                        key,
                        retrieved_at_unix_seconds: unix_seconds(self.clock.now()),
                        content,
                    };
                    self.write_entry(&path, &entry)?;
                    Ok(entry.content)
                }
                Err(failure) => stale.map(|entry| entry.content).ok_or(failure),
            },
        }
    }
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
        let cached = self.cached(key, || {
            self.upstream
                .resolve_revision(revision)
                .map(|resolution| match resolution {
                    RevisionResolution::Commit(commit) => CachedRevision::Commit {
                        commit: CachedCommitId(commit),
                    },
                    RevisionResolution::RevisionNotFound => CachedRevision::RevisionNotFound,
                })
        })?;
        Ok(match cached {
            CachedRevision::Commit { commit } => RevisionResolution::Commit(commit.0),
            CachedRevision::RevisionNotFound => RevisionResolution::RevisionNotFound,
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
        let cached = self.cached(key, || {
            self.upstream
                .fetch_file(location)
                .map(|content| match content {
                    RemoteFileContent::Found(text) => CachedContent::Found { text },
                    RemoteFileContent::NotFound => CachedContent::NotFound,
                })
        })?;
        Ok(match cached {
            CachedContent::Found { text } => RemoteFileContent::Found(text),
            CachedContent::NotFound => RemoteFileContent::NotFound,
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
    fn times_before_the_epoch_count_as_zero_seconds() {
        assert_eq!(unix_seconds(UNIX_EPOCH - Duration::from_secs(5)), 0);
        assert_eq!(unix_seconds(UNIX_EPOCH + Duration::from_secs(5)), 5);
    }

    #[test]
    fn input_output_errors_become_cache_failures() {
        let error = io::Error::new(io::ErrorKind::PermissionDenied, "denied");
        assert_eq!(
            cache_failure(&error),
            RemoteRetrievalFailure::Cache {
                detail: "denied".to_owned()
            }
        );
    }
}
