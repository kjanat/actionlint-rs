use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use actionlint_host_interfaces::{
    Clock, RemoteFileContent, RemoteFileLocation, RemoteRepositoryFiles, RemoteRetrievalFailure,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const CACHE_APPLICATION_DIRECTORY: &str = "actionlint";
const CACHE_FORMAT_DIRECTORY: &str = "remote-repository-files-v1";
const KEY_SEPARATOR: &str = "\u{0}";
const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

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
struct CacheKey {
    host: String,
    owner: String,
    repository: String,
    git_ref: String,
    path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum CachedContent {
    Found { text: String },
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CacheEntry {
    key: CacheKey,
    retrieved_at_unix_seconds: u64,
    content: CachedContent,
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

    fn entry_path(&self, key: &CacheKey) -> PathBuf {
        let identity = [
            key.host.as_str(),
            key.owner.as_str(),
            key.repository.as_str(),
            key.git_ref.as_str(),
            key.path.as_str(),
        ]
        .join(KEY_SEPARATOR);
        let digest = Sha256::digest(identity.as_bytes());
        let name: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        self.directory
            .join(name.get(..2).unwrap_or_default())
            .join(format!("{name}.json"))
    }

    fn read_entry(&self, path: &Path, key: &CacheKey) -> Option<CacheEntry> {
        let text = fs::read_to_string(path).ok()?;
        serde_json::from_str::<CacheEntry>(&text)
            .ok()
            .filter(|entry| entry.key == *key)
    }

    fn freshness_of(&self, entry: &CacheEntry) -> EntryFreshness {
        if matches!(entry.content, CachedContent::Found { .. })
            && is_full_commit_id(&entry.key.git_ref)
        {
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

    fn write_entry(
        &self,
        path: &Path,
        key: CacheKey,
        content: &RemoteFileContent,
    ) -> Result<(), RemoteRetrievalFailure> {
        let entry = CacheEntry {
            key,
            retrieved_at_unix_seconds: unix_seconds(self.clock.now()),
            content: match content {
                RemoteFileContent::Found(text) => CachedContent::Found { text: text.clone() },
                RemoteFileContent::NotFound => CachedContent::NotFound,
            },
        };
        let text = serde_json::to_string(&entry).map_err(|error| cache_failure(&error))?;
        let parent = path.parent().unwrap_or(&self.directory);
        fs::create_dir_all(parent).map_err(|error| cache_failure(&error))?;
        let temporary = path.with_extension(format!("json.{}.tmp", process::id()));
        fs::write(&temporary, text).map_err(|error| cache_failure(&error))?;
        fs::rename(&temporary, path).map_err(|error| {
            let _ = fs::remove_file(&temporary);
            cache_failure(&error)
        })
    }
}

impl<Upstream: RemoteRepositoryFiles, SystemTimeSource: Clock> RemoteRepositoryFiles
    for CachedRemoteRepositoryFiles<Upstream, SystemTimeSource>
{
    fn fetch_file(
        &self,
        location: &RemoteFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        let key = cache_key_of(location);
        let path = self.entry_path(&key);
        let cached = self.read_entry(&path, &key);
        let freshness = cached.as_ref().map(|entry| self.freshness_of(entry));
        match (cached, freshness, self.policy.network_access) {
            (Some(entry), Some(EntryFreshness::Immutable | EntryFreshness::Fresh), _)
            | (Some(entry), _, NetworkAccess::Offline) => Ok(content_of(entry)),
            (None, _, NetworkAccess::Offline) => Err(RemoteRetrievalFailure::NotCachedWhileOffline),
            (stale, _, NetworkAccess::Online) => match self.upstream.fetch_file(location) {
                Ok(content) => {
                    self.write_entry(&path, key, &content)?;
                    Ok(content)
                }
                Err(failure) => stale.map(content_of).ok_or(failure),
            },
        }
    }
}

fn cache_key_of(location: &RemoteFileLocation) -> CacheKey {
    let repository = &location.revision.repository;
    let git_ref = &location.revision.git_ref;
    CacheKey {
        host: repository.host.name().to_owned(),
        owner: repository.owner.to_ascii_lowercase(),
        repository: repository.name.to_ascii_lowercase(),
        git_ref: if is_full_commit_id(git_ref) {
            git_ref.to_ascii_lowercase()
        } else {
            git_ref.clone()
        },
        path: location.path.clone(),
    }
}

fn content_of(entry: CacheEntry) -> RemoteFileContent {
    match entry.content {
        CachedContent::Found { text } => RemoteFileContent::Found(text),
        CachedContent::NotFound => RemoteFileContent::NotFound,
    }
}

pub(crate) fn is_full_commit_id(git_ref: &str) -> bool {
    matches!(git_ref.len(), 40 | 64) && git_ref.bytes().all(|byte| byte.is_ascii_hexdigit())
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
    fn full_commit_ids_have_40_or_64_hexadecimal_digits() {
        assert!(is_full_commit_id(&"a".repeat(40)));
        assert!(is_full_commit_id(&"F".repeat(64)));
        assert!(!is_full_commit_id(&"a".repeat(39)));
        assert!(!is_full_commit_id(&"g".repeat(40)));
        assert!(!is_full_commit_id("v4"));
    }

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
