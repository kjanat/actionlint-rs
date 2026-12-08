use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use actionlint_host_interfaces::{
    Clock, InMemoryRemoteRepositoryFiles, RemoteFileContent, RemoteRepositoryFiles,
    RemoteRetrievalFailure,
};
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NamedReferenceFreshness,
    NetworkAccess, RemoteFileCachePolicy, default_cache_directory,
};

use crate::remote_references::location;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const COMMIT: &str = "3d3c42e5aac5ba805825da76410c181273ba90b1";

#[derive(Clone)]
struct TestClock(Rc<Cell<SystemTime>>);

impl TestClock {
    fn new() -> Self {
        Self(Rc::new(Cell::new(UNIX_EPOCH + DAY * 20_000)))
    }

    fn advance(&self, duration: Duration) {
        self.0.set(self.0.get() + duration);
    }
}

impl Clock for TestClock {
    fn now(&self) -> SystemTime {
        self.0.get()
    }
}

struct CacheDirectory(PathBuf);

impl CacheDirectory {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("remote-file-cache")
            .join(name);
        match fs::remove_dir_all(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        Self(path)
    }
}

impl Drop for CacheDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn policy(network_access: NetworkAccess) -> RemoteFileCachePolicy {
    RemoteFileCachePolicy {
        network_access,
        named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
    }
}

fn cache(
    upstream: InMemoryRemoteRepositoryFiles,
    clock: &TestClock,
    directory: &CacheDirectory,
    network_access: NetworkAccess,
) -> CachedRemoteRepositoryFiles<InMemoryRemoteRepositoryFiles, TestClock> {
    CachedRemoteRepositoryFiles::new(
        upstream,
        clock.clone(),
        &directory.0,
        policy(network_access),
    )
}

fn found(text: &str) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
    Ok(RemoteFileContent::Found(text.to_owned()))
}

#[test]
fn the_default_freshness_refetches_named_references_after_a_day() {
    assert_eq!(
        DEFAULT_NAMED_REFERENCE_FRESHNESS,
        NamedReferenceFreshness::RefetchAfter(DAY)
    );
    assert!(default_cache_directory().is_some_and(|directory| directory.ends_with("actionlint")));
}

#[test]
fn a_cache_hit_needs_no_second_fetch() {
    let directory = CacheDirectory::new("hit");
    let clock = TestClock::new();
    let file = location("Octo", "Act", "v1", "action.yml");
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "first"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(cached.fetch_file(&file), found("first"));
    clock.advance(DAY);
    assert_eq!(cached.fetch_file(&file), found("first"));
    assert_eq!(
        cached.fetch_file(&location("octo", "act", "v1", "action.yml")),
        found("first")
    );
    assert_eq!(cached.upstream().fetches().len(), 1);
}

#[test]
fn a_named_reference_is_refetched_once_it_is_stale() {
    let directory = CacheDirectory::new("stale");
    let clock = TestClock::new();
    let file = location("octo", "act", "main", "action.yml");
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "old"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(first.fetch_file(&file), found("old"));
    clock.advance(DAY + Duration::from_secs(1));
    let second = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "new"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(second.fetch_file(&file), found("new"));
    assert_eq!(second.fetch_file(&file), found("new"));
    assert_eq!(second.upstream().fetches().len(), 1);
}

#[test]
fn a_full_commit_reference_is_never_refetched() {
    let directory = CacheDirectory::new("immutable");
    let clock = TestClock::new();
    let file = location("octo", "act", COMMIT, "action.yml");
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "pinned"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(first.fetch_file(&file), found("pinned"));
    clock.advance(DAY * 3650);
    let second = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let upper_case = location("octo", "act", &COMMIT.to_ascii_uppercase(), "action.yml");
    assert_eq!(second.fetch_file(&upper_case), found("pinned"));
    assert_eq!(second.upstream().fetches(), []);
}

#[test]
fn a_missing_file_is_cached_until_it_is_stale_even_at_a_commit() {
    let directory = CacheDirectory::new("negative");
    let clock = TestClock::new();
    let file = location("octo", "act", COMMIT, "action.yml");
    let first = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(first.fetch_file(&file), Ok(RemoteFileContent::NotFound));
    clock.advance(DAY);
    assert_eq!(first.fetch_file(&file), Ok(RemoteFileContent::NotFound));
    assert_eq!(first.upstream().fetches().len(), 1);
    clock.advance(Duration::from_secs(1));
    let second = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "published"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(second.fetch_file(&file), found("published"));
}

#[test]
fn offline_mode_reads_only_the_cache_and_accepts_stale_entries() {
    let directory = CacheDirectory::new("offline");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let online = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "warm"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(online.fetch_file(&file), found("warm"));
    clock.advance(DAY * 30);
    let offline = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "never read"),
        &clock,
        &directory,
        NetworkAccess::Offline,
    );
    assert_eq!(offline.fetch_file(&file), found("warm"));
    assert_eq!(
        offline.fetch_file(&location("octo", "act", "v2", "action.yml")),
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    );
    assert_eq!(offline.upstream().fetches(), []);
}

#[test]
fn a_failed_refetch_falls_back_to_the_stale_entry() {
    let directory = CacheDirectory::new("fallback");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let unreachable = RemoteRetrievalFailure::Transport {
        detail: "unreachable".to_owned(),
    };
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "stale"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(first.fetch_file(&file), found("stale"));
    clock.advance(DAY * 2);
    let failing = location("octo", "act", "v2", "action.yml");
    let second = cache(
        InMemoryRemoteRepositoryFiles::new()
            .with_failure(&file, unreachable.clone())
            .with_failure(&failing, unreachable.clone()),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(second.fetch_file(&file), found("stale"));
    assert_eq!(second.fetch_file(&failing), Err(unreachable));
}

#[test]
fn an_unreadable_entry_is_refetched_and_replaced() {
    let directory = CacheDirectory::new("corrupt");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "good"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(first.fetch_file(&file), found("good"));
    let entries = entry_files(&directory.0);
    assert_eq!(entries.len(), 1);
    fs::write(&entries[0], "{not json").unwrap();
    assert_eq!(first.fetch_file(&file), found("good"));
    assert_eq!(first.upstream().fetches().len(), 2);
    assert!(fs::read_to_string(&entries[0]).unwrap().starts_with('{'));
    assert_eq!(first.fetch_file(&file), found("good"));
    assert_eq!(first.upstream().fetches().len(), 2);
}

#[test]
fn a_cache_that_cannot_be_written_is_a_typed_failure() {
    let directory = CacheDirectory::new("unwritable");
    fs::create_dir_all(directory.0.parent().unwrap()).unwrap();
    fs::write(&directory.0, "a file where the cache directory belongs").unwrap();
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "text"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert!(matches!(
        cached.fetch_file(&file),
        Err(RemoteRetrievalFailure::Cache { .. })
    ));
    fs::remove_file(&directory.0).unwrap();
}

#[test]
fn an_entry_that_cannot_be_replaced_is_a_typed_failure_and_leaves_no_temporary_file() {
    let directory = CacheDirectory::new("unreplaceable");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "text"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(cached.fetch_file(&file), found("text"));
    let entry = entry_files(&directory.0).remove(0);
    fs::remove_file(&entry).unwrap();
    fs::create_dir_all(entry.join("occupied")).unwrap();
    assert!(matches!(
        cached.fetch_file(&file),
        Err(RemoteRetrievalFailure::Cache { .. })
    ));
    let siblings: Vec<PathBuf> = fs::read_dir(entry.parent().unwrap())
        .unwrap()
        .map(|sibling| sibling.unwrap().path())
        .collect();
    assert_eq!(siblings, [entry]);
}

fn entry_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}
