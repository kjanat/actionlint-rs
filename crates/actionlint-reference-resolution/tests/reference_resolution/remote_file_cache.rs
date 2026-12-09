use indoc::{formatdoc, indoc};
use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use actionlint_host_interfaces::{
    CachedRevisionResolution, Clock, CommitId, CommittedFileLocation, InMemoryFileSystem,
    InMemoryRemoteRepositoryFiles, RemoteCommit, RemoteFileContent, RemoteFileLocation,
    RemoteRepositoryFiles, RemoteRetrievalFailure, RemoteRevision, RevisionResolution, SystemClock,
};
use actionlint_project_discovery::discover_directory_selecting;
use actionlint_project_model::{CachedAnswerAfterRefetchFailure, UsesSiteId};
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NamedReferenceFreshness,
    NetworkAccess, RemoteFileCachePolicy, default_cache_directory, resolve_references,
};

use crate::OutsideGit;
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

fn cache<Upstream: RemoteRepositoryFiles>(
    upstream: Upstream,
    clock: &TestClock,
    directory: &CacheDirectory,
    network_access: NetworkAccess,
) -> CachedRemoteRepositoryFiles<Upstream, TestClock> {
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

fn commit(text: &str) -> CommitId {
    CommitId::parse(text).unwrap()
}

fn at(location: &RemoteFileLocation, commit_id: &CommitId) -> CommittedFileLocation {
    CommittedFileLocation {
        commit: RemoteCommit {
            repository: location.revision.repository.clone(),
            commit: commit_id.clone(),
        },
        path: location.path.clone(),
    }
}

fn pinned(
    remote: &impl RemoteRepositoryFiles,
    location: &RemoteFileLocation,
) -> CommittedFileLocation {
    match remote.resolve_revision(&location.revision) {
        Ok(RevisionResolution::Commit(commit_id)) => at(location, &commit_id),
        other => panic!("{other:?}"),
    }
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
fn a_cache_hit_needs_no_second_resolution_or_fetch() {
    let directory = CacheDirectory::new("hit");
    let clock = TestClock::new();
    let file = location("Octo", "Act", "v1", "action.yml");
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "first"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let at_commit = pinned(&cached, &file);
    assert_eq!(cached.fetch_file(&at_commit), found("first"));
    clock.advance(DAY);
    assert_eq!(pinned(&cached, &file), at_commit);
    assert_eq!(cached.fetch_file(&at_commit), found("first"));
    let lower_case = location("octo", "act", "v1", "action.yml");
    assert_eq!(
        cached.fetch_file(&at(&lower_case, &at_commit.commit.commit)),
        found("first")
    );
    assert_eq!(cached.upstream().resolutions().len(), 1);
    assert_eq!(cached.upstream().fetches().len(), 1);
}

#[test]
fn a_named_reference_is_resolved_again_once_it_is_stale() {
    let directory = CacheDirectory::new("stale");
    let clock = TestClock::new();
    let file = location("octo", "act", "main", "action.yml");
    let old = commit(&"a".repeat(40));
    let new = commit(&"b".repeat(40));
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_revision(&file.revision, old.clone()),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(pinned(&first, &file), at(&file, &old));
    clock.advance(DAY + Duration::from_secs(1));
    let second = cache(
        InMemoryRemoteRepositoryFiles::new().with_revision(&file.revision, new.clone()),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(pinned(&second, &file), at(&file, &new));
    assert_eq!(pinned(&second, &file), at(&file, &new));
    assert_eq!(second.upstream().resolutions().len(), 1);
}

#[test]
fn a_full_commit_reference_is_never_resolved_and_its_file_never_refetched() {
    let directory = CacheDirectory::new("immutable");
    let clock = TestClock::new();
    let file = location("octo", "act", COMMIT, "action.yml");
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "pinned"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let upper_case = location("octo", "act", &COMMIT.to_ascii_uppercase(), "action.yml");
    assert_eq!(pinned(&first, &upper_case), at(&file, &commit(COMMIT)));
    assert_eq!(first.fetch_file(&pinned(&first, &file)), found("pinned"));
    clock.advance(DAY * 3650);
    let second = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Offline,
    );
    assert_eq!(
        second.fetch_file(&pinned(&second, &upper_case)),
        found("pinned")
    );
    assert_eq!(first.upstream().resolutions(), []);
    assert_eq!(second.upstream().fetches(), []);
}

#[test]
fn a_missing_file_is_cached_until_it_is_stale_even_at_a_commit() {
    let directory = CacheDirectory::new("negative");
    let clock = TestClock::new();
    let file = location("octo", "act", COMMIT, "action.yml");
    let at_commit = at(&file, &commit(COMMIT));
    let first = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(
        first.fetch_file(&at_commit),
        Ok(RemoteFileContent::NotFound)
    );
    clock.advance(DAY);
    assert_eq!(
        first.fetch_file(&at_commit),
        Ok(RemoteFileContent::NotFound)
    );
    assert_eq!(first.upstream().fetches().len(), 1);
    clock.advance(Duration::from_secs(1));
    let second = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "published"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(second.fetch_file(&at_commit), found("published"));
}

#[test]
fn a_missing_revision_is_cached_like_a_found_one() {
    let directory = CacheDirectory::new("missing-revision");
    let clock = TestClock::new();
    let missing = location("octo", "act", "v9", "action.yml").revision;
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(
        cached.resolve_revision(&missing),
        Ok(RevisionResolution::RevisionNotFound)
    );
    assert_eq!(
        cached.resolve_revision(&missing),
        Ok(RevisionResolution::RevisionNotFound)
    );
    assert_eq!(cached.upstream().resolutions().len(), 1);
}

#[test]
fn offline_mode_reads_the_recorded_commit_and_accepts_stale_entries() {
    let directory = CacheDirectory::new("offline");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let online = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "warm"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let at_commit = pinned(&online, &file);
    assert_eq!(online.fetch_file(&at_commit), found("warm"));
    clock.advance(DAY * 30);
    let offline = cache(
        InMemoryRemoteRepositoryFiles::new()
            .with_revision(&file.revision, commit(COMMIT))
            .with_file(&file, "never read"),
        &clock,
        &directory,
        NetworkAccess::Offline,
    );
    assert_eq!(pinned(&offline, &file), at_commit);
    assert_eq!(offline.fetch_file(&at_commit), found("warm"));
    assert_eq!(
        offline.resolve_revision(&location("octo", "act", "v2", "action.yml").revision),
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    );
    assert_eq!(
        offline.fetch_file(&at(&file, &commit(COMMIT))),
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    );
    assert_eq!(offline.upstream().resolutions(), []);
    assert_eq!(offline.upstream().fetches(), []);
}

#[test]
fn a_failed_resolution_falls_back_to_the_stale_entry() {
    let directory = CacheDirectory::new("fallback");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "stale"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let at_commit = pinned(&first, &file);
    assert_eq!(first.fetch_file(&at_commit), found("stale"));
    clock.advance(DAY * 2);
    let unreachable = RemoteRetrievalFailure::Transport {
        detail: "unreachable".to_owned(),
    };
    let failing = cache(
        FailingRemote(unreachable.clone()),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(
        failing.resolve_revision(&file.revision),
        Ok(RevisionResolution::ServedFromCacheAfterRefetchFailed {
            cached: CachedRevisionResolution::Commit(at_commit.commit.commit.clone()),
            refetch_failure: unreachable.clone(),
        })
    );
    assert_eq!(failing.fetch_file(&at_commit), found("stale"));
    assert_eq!(
        failing.resolve_revision(&location("octo", "act", "v2", "action.yml").revision),
        Err(unreachable.clone())
    );
    assert_eq!(
        failing.fetch_file(&at(&file, &commit(COMMIT))),
        Err(unreachable)
    );
}

#[test]
fn a_failed_refetch_of_a_missing_file_serves_the_cached_answer_with_the_failure() {
    let directory = CacheDirectory::new("missing-file-fallback");
    let clock = TestClock::new();
    let at_commit = at(
        &location("octo", "act", COMMIT, "action.yml"),
        &commit(COMMIT),
    );
    let first = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(
        first.fetch_file(&at_commit),
        Ok(RemoteFileContent::NotFound)
    );
    clock.advance(DAY * 2);
    let unreachable = RemoteRetrievalFailure::Transport {
        detail: "unreachable".to_owned(),
    };
    let failing = cache(
        FailingRemote(unreachable.clone()),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(
        failing.fetch_file(&at_commit),
        Ok(
            RemoteFileContent::NotFoundServedFromCacheAfterRefetchFailed {
                refetch_failure: unreachable
            }
        )
    );
}

#[test]
fn a_reference_read_from_the_cache_after_a_failed_refetch_is_resolved_and_recorded() {
    let directory = CacheDirectory::new("resolution-fallback");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(
            &file,
            indoc! {r#"
                name: Act
                description: Act
                runs:
                  using: node24
                  main: index.js
            "#},
        ),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let at_commit = pinned(&first, &file);
    assert!(matches!(
        first.fetch_file(&at_commit),
        Ok(RemoteFileContent::Found(_))
    ));
    clock.advance(DAY * 2);
    let failing = cache(
        FailingRemote(RemoteRetrievalFailure::UnexpectedStatus { status: 503 }),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/act@v1
                  - uses: octo/act@v1
        "#},
    );
    let discovered =
        discover_directory_selecting(&file_system, &OutsideGit, Path::new("repo"), &|_| true)
            .unwrap();
    let project = resolve_references(discovered, &file_system, &failing).unwrap();
    assert_eq!(project.unavailable_references(), []);
    assert!(
        project
            .documents()
            .iter()
            .any(|document| document.source().name() == "github.com/octo/act/action.yml@v1")
    );
    let sites: Vec<UsesSiteId> = project
        .uses_sites()
        .into_iter()
        .map(|site| site.id)
        .collect();
    assert_eq!(sites.len(), 2);
    assert_eq!(
        project
            .cached_answers_after_refetch_failure()
            .cloned()
            .collect::<Vec<_>>(),
        sites
            .into_iter()
            .map(|site| CachedAnswerAfterRefetchFailure {
                site,
                remote: "octo/act@v1".to_owned(),
                refetch_failure: "the server answered with status 503".to_owned(),
            })
            .collect::<Vec<_>>()
    );
}

struct FailingRemote(RemoteRetrievalFailure);

impl RemoteRepositoryFiles for FailingRemote {
    fn resolve_revision(
        &self,
        _revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        Err(self.0.clone())
    }

    fn fetch_file(
        &self,
        _location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        Err(self.0.clone())
    }
}

#[test]
fn an_unreadable_entry_is_refetched_and_replaced() {
    let directory = CacheDirectory::new("corrupt");
    let clock = TestClock::new();
    let file = location("octo", "act", COMMIT, "action.yml");
    let at_commit = at(&file, &commit(COMMIT));
    let first = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "good"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(first.fetch_file(&at_commit), found("good"));
    let entries = entry_files(&directory.0);
    assert_eq!(entries.len(), 1);
    fs::write(&entries[0], "{not json").unwrap();
    assert_eq!(first.fetch_file(&at_commit), found("good"));
    assert_eq!(first.upstream().fetches().len(), 2);
    assert!(fs::read_to_string(&entries[0]).unwrap().starts_with('{'));
    assert_eq!(first.fetch_file(&at_commit), found("good"));
    assert_eq!(first.upstream().fetches().len(), 2);
}

#[test]
fn a_recorded_commit_that_is_not_a_full_commit_id_is_resolved_again() {
    let directory = CacheDirectory::new("invalid-commit");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new().with_revision(&file.revision, commit(COMMIT)),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(pinned(&cached, &file), at(&file, &commit(COMMIT)));
    let entries = entry_files(&directory.0);
    let recorded = fs::read_to_string(&entries[0]).unwrap();
    assert!(recorded.contains(COMMIT), "{recorded}");
    fs::write(&entries[0], recorded.replace(COMMIT, "main")).unwrap();
    assert_eq!(pinned(&cached, &file), at(&file, &commit(COMMIT)));
    assert_eq!(cached.upstream().resolutions().len(), 2);
}

#[test]
fn a_cache_that_cannot_be_written_is_a_typed_failure() {
    let directory = CacheDirectory::new("unwritable");
    fs::create_dir_all(directory.0.parent().unwrap()).unwrap();
    fs::write(&directory.0, "a file where the cache directory belongs").unwrap();
    let clock = TestClock::new();
    let file = location("octo", "act", COMMIT, "action.yml");
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "text"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert!(matches!(
        cached.fetch_file(&at(&file, &commit(COMMIT))),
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
    let at_commit = pinned(&cached, &file);
    let entry = entry_files(&directory.0).remove(0);
    fs::remove_file(&entry).unwrap();
    fs::create_dir_all(entry.join("occupied")).unwrap();
    assert!(matches!(
        cached.resolve_revision(&file.revision),
        Err(RemoteRetrievalFailure::Cache { .. })
    ));
    let siblings: Vec<PathBuf> = fs::read_dir(entry.parent().unwrap())
        .unwrap()
        .map(|sibling| sibling.unwrap().path())
        .collect();
    assert_eq!(siblings, [entry]);
    assert_eq!(cached.fetch_file(&at_commit), found("text"));
}

#[test]
fn analyses_that_write_one_entry_at_once_each_receive_the_fetched_content() {
    let directory = CacheDirectory::new("concurrent-writers");
    let file = location("octo", "act", "v1", "action.yml");
    let writers = 8;
    for _ in 0..25 {
        match fs::remove_dir_all(&directory.0) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        let start = Barrier::new(writers);
        let resolutions: Vec<Result<RevisionResolution, RemoteRetrievalFailure>> =
            thread::scope(|scope| {
                let handles: Vec<_> = (0..writers)
                    .map(|_| {
                        scope.spawn(|| {
                            let cached = CachedRemoteRepositoryFiles::new(
                                InMemoryRemoteRepositoryFiles::new().with_file(&file, "text"),
                                SystemClock,
                                &directory.0,
                                policy(NetworkAccess::Online),
                            );
                            start.wait();
                            cached.resolve_revision(&file.revision)
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| handle.join().unwrap())
                    .collect()
            });
        assert!(
            resolutions
                .iter()
                .all(|resolution| matches!(resolution, Ok(RevisionResolution::Commit(_)))),
            "{resolutions:?}"
        );
        assert_eq!(entry_files(&directory.0).len(), 1);
    }
}

const SUITE_CALLING_INNER: &str = indoc! {r#"
        name: n
        description: d
        runs:
          using: composite
          steps:
            - uses: $/inner
    "#};

fn inner_manifest(input: &str) -> String {
    formatdoc!(
        r#"
            name: n
            description: d
            inputs:
              {input}: {{}}
            runs:
              using: node24
              main: index.js
        "#
    )
}

#[test]
fn a_moved_tag_keeps_every_file_of_one_analysis_at_the_commit_the_cache_recorded() {
    let directory = CacheDirectory::new("moved-tag");
    let clock = TestClock::new();
    let suite = location("octo", "suite", "v1", "action.yml");
    let inner = location("octo", "suite", "v1", "inner/action.yml");
    let old = commit(&"a".repeat(40));
    let new = commit(&"b".repeat(40));
    let warming = cache(
        InMemoryRemoteRepositoryFiles::new()
            .with_revision(&suite.revision, old.clone())
            .with_file_at_commit(&at(&suite, &old), SUITE_CALLING_INNER),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    assert_eq!(
        warming.fetch_file(&pinned(&warming, &suite)),
        found(SUITE_CALLING_INNER)
    );
    let moved = cache(
        InMemoryRemoteRepositoryFiles::new()
            .with_revision(&suite.revision, new.clone())
            .with_file_at_commit(&at(&suite, &old), SUITE_CALLING_INNER)
            .with_file_at_commit(&at(&inner, &old), inner_manifest("old"))
            .with_file_at_commit(&at(&suite, &new), SUITE_CALLING_INNER)
            .with_file_at_commit(&at(&inner, &new), inner_manifest("new")),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/suite@v1
                  - uses: octo/suite/inner@v1
        "#},
    );
    let discovered =
        discover_directory_selecting(&file_system, &OutsideGit, Path::new("repo"), &|_| true)
            .unwrap();
    let project = resolve_references(discovered, &file_system, &moved).unwrap();
    let inner_texts: Vec<&str> = project
        .documents()
        .iter()
        .filter(|document| document.source().name().ends_with("inner/action.yml@v1"))
        .map(|document| document.source().text())
        .collect();
    assert_eq!(inner_texts, [inner_manifest("old")]);
    assert_eq!(moved.upstream().resolutions(), []);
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
