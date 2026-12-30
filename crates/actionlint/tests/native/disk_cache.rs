use indoc::formatdoc;
use indoc::indoc;
use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Barrier;
use std::thread;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use actionlint::host::BearerToken;
use actionlint::host::CachedRevisionResolution;
use actionlint::host::CommitId;
use actionlint::host::CommittedFileLocation;
use actionlint::host::DEFAULT_NAMED_REFERENCE_FRESHNESS;
use actionlint::host::NamedReferenceFreshness;
use actionlint::host::NetworkAccess;
use actionlint::host::RemoteCommit;
use actionlint::host::RemoteFileCachePolicy;
use actionlint::host::RemoteFileContent;
use actionlint::host::RemoteRepositoryFiles;
use actionlint::host::RemoteRetrievalFailure;
use actionlint::host::RevisionResolution;
use actionlint::loading::discover_directory_selecting;
use actionlint::loading::resolve_references;
use actionlint::memory::InMemoryFileSystem;
use actionlint::memory::InMemoryRemoteRepositoryFiles;
use actionlint::memory::NoGitRepository;
use actionlint::native::cache_dir::user_cache_directory_of;
use actionlint::native::clock::Clock;
use actionlint::native::clock::SystemClock;
use actionlint::native::disk_cache::CachedRemoteRepositoryFiles;
use actionlint::native::github::github_remote_files_with_policy;
use actionlint_semantic::ReferenceUnavailability;
use actionlint_semantic::RemoteFileLocation;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;

fn location(owner: &str, repository: &str, git_ref: &str, path: &str) -> RemoteFileLocation {
    RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: owner.to_owned(),
                name: repository.to_owned(),
            },
            git_ref: git_ref.to_owned(),
        },
        path: path.to_owned(),
    }
}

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
fn default_freshness_refetches_named_references_after_a_day() {
    similar_asserts::assert_eq!(
        actual: DEFAULT_NAMED_REFERENCE_FRESHNESS,
        expected: NamedReferenceFreshness::RefetchAfter(DAY)
    );
    similar_asserts::assert_eq!(
        actual: user_cache_directory_of("actionlint")
            .and_then(|directory| directory.file_name().map(std::ffi::OsStr::to_owned)),
        expected: Some("actionlint".into())
    );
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
    similar_asserts::assert_eq!(actual: cached.fetch_file(&at_commit), expected: found("first"));
    clock.advance(DAY);
    similar_asserts::assert_eq!(actual: pinned(&cached, &file), expected: at_commit);
    similar_asserts::assert_eq!(actual: cached.fetch_file(&at_commit), expected: found("first"));
    let lower_case = location("octo", "act", "v1", "action.yml");
    similar_asserts::assert_eq!(
        actual: cached.fetch_file(&at(&lower_case, &at_commit.commit.commit)),
        expected: found("first")
    );
    similar_asserts::assert_eq!(actual: cached.upstream().resolutions().len(), expected: 1);
    similar_asserts::assert_eq!(actual: cached.upstream().fetches().len(), expected: 1);
}

#[test]
fn offline_github_reads_only_the_answers_for_the_current_credentials() {
    let directory = CacheDirectory::new("credentials");
    let file = location("octo", "private", "HEAD", "action.yml");
    let pinned_file = at(&file, &commit(COMMIT));
    let private_token = "test-token-with-access";
    let authenticated = CachedRemoteRepositoryFiles::for_token(
        InMemoryRemoteRepositoryFiles::new()
            .with_revision(&file.revision, commit(COMMIT))
            .with_file(&file, "private"),
        SystemClock,
        &directory.0,
        policy(NetworkAccess::Online),
        BearerToken::new(private_token).as_ref(),
    );
    similar_asserts::assert_eq!(actual: pinned(&authenticated, &file), expected: pinned_file);
    similar_asserts::assert_eq!(actual: authenticated.fetch_file(&pinned_file), expected: found("private"));

    let anonymous = CachedRemoteRepositoryFiles::new(
        InMemoryRemoteRepositoryFiles::new(),
        SystemClock,
        &directory.0,
        policy(NetworkAccess::Online),
    );
    similar_asserts::assert_eq!(
        actual: anonymous.resolve_revision(&file.revision),
        expected: Ok(RevisionResolution::RevisionNotFound)
    );
    similar_asserts::assert_eq!(actual: anonymous.fetch_file(&pinned_file), expected: Ok(RemoteFileContent::NotFound));

    let offline = |token: Option<&str>| {
        let client = github_remote_files_with_policy(
            "test",
            policy(NetworkAccess::Offline),
            &directory.0,
            |_| token.map(str::to_owned),
        );
        (
            client.resolve_revision(&file.revision),
            client.fetch_file(&pinned_file),
        )
    };
    similar_asserts::assert_eq!(
        actual: offline(Some(private_token)),
        expected: (Ok(RevisionResolution::Commit(commit(COMMIT))), found("private"))
    );
    similar_asserts::assert_eq!(
        actual: offline(None),
        expected: (Ok(RevisionResolution::RevisionNotFound), Ok(RemoteFileContent::NotFound))
    );
    similar_asserts::assert_eq!(
        actual: offline(Some("a-different-token")),
        expected: (Err(RemoteRetrievalFailure::NotCachedWhileOffline), Err(RemoteRetrievalFailure::NotCachedWhileOffline))
    );
    for path in entry_files(&directory.0) {
        assert!(!path.to_string_lossy().contains(private_token));
        assert!(!fs::read_to_string(path).unwrap().contains(private_token));
    }
}

#[test]
fn stale_named_reference_resolves_again() {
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
    similar_asserts::assert_eq!(actual: pinned(&first, &file), expected: at(&file, &old));
    clock.advance(DAY + Duration::from_secs(1));
    let second = cache(
        InMemoryRemoteRepositoryFiles::new().with_revision(&file.revision, new.clone()),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    similar_asserts::assert_eq!(actual: pinned(&second, &file), expected: at(&file, &new));
    similar_asserts::assert_eq!(actual: pinned(&second, &file), expected: at(&file, &new));
    similar_asserts::assert_eq!(actual: second.upstream().resolutions().len(), expected: 1);
}

#[test]
fn cache_never_resolves_full_commit_reference_or_refetches_its_file() {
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
    similar_asserts::assert_eq!(actual: pinned(&first, &upper_case), expected: at(&file, &commit(COMMIT)));
    similar_asserts::assert_eq!(actual: first.fetch_file(&pinned(&first, &file)), expected: found("pinned"));
    clock.advance(DAY * 3650);
    let second = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Offline,
    );
    similar_asserts::assert_eq!(
        actual: second.fetch_file(&pinned(&second, &upper_case)),
        expected: found("pinned")
    );
    similar_asserts::assert_eq!(actual: first.upstream().resolutions(), expected: []);
    similar_asserts::assert_eq!(actual: second.upstream().fetches(), expected: []);
}

#[test]
fn cache_keeps_missing_file_until_stale_even_at_commit() {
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
    similar_asserts::assert_eq!(
        actual: first.fetch_file(&at_commit),
        expected: Ok(RemoteFileContent::NotFound)
    );
    clock.advance(DAY);
    similar_asserts::assert_eq!(
        actual: first.fetch_file(&at_commit),
        expected: Ok(RemoteFileContent::NotFound)
    );
    similar_asserts::assert_eq!(actual: first.upstream().fetches().len(), expected: 1);
    clock.advance(Duration::from_secs(1));
    let second = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, "published"),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    similar_asserts::assert_eq!(actual: second.fetch_file(&at_commit), expected: found("published"));
}

#[test]
fn cache_keeps_missing_revision_like_present_one() {
    let directory = CacheDirectory::new("missing-revision");
    let clock = TestClock::new();
    let missing = location("octo", "act", "v9", "action.yml").revision;
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    similar_asserts::assert_eq!(
        actual: cached.resolve_revision(&missing),
        expected: Ok(RevisionResolution::RevisionNotFound)
    );
    similar_asserts::assert_eq!(
        actual: cached.resolve_revision(&missing),
        expected: Ok(RevisionResolution::RevisionNotFound)
    );
    similar_asserts::assert_eq!(actual: cached.upstream().resolutions().len(), expected: 1);
}

#[test]
fn older_cached_misses_may_have_come_from_arbitrary_http_422_responses() {
    let directory = CacheDirectory::new("legacy-negative");
    let clock = TestClock::new();
    let revision = location("octo", "act", "v2", "action.yml").revision;
    let old = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    old.resolve_revision(&revision).unwrap();
    let path = entry_files(&directory.0).pop().unwrap();
    let entry = fs::read_to_string(&path)
        .unwrap()
        .replace("missing-revision", "revision-not-found");
    fs::write(&path, entry).unwrap();
    let current = cache(
        InMemoryRemoteRepositoryFiles::new().with_revision(&revision, commit(COMMIT)),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    similar_asserts::assert_eq!(actual: current.resolve_revision(&revision), expected: Ok(RevisionResolution::Commit(commit(COMMIT))));
}

#[test]
fn a_new_miss_cannot_use_access_from_before_the_repository_became_private() {
    for reference in ["v2", "v1", COMMIT] {
        let directory = CacheDirectory::new("lost-access");
        let clock = TestClock::new();
        let head = location("octo", "act", "HEAD", "").revision;
        let tag = location("octo", "act", "v1", "").revision;
        let unrelated = location("octo", "other", "HEAD", "").revision;
        let before = cache(
            InMemoryRemoteRepositoryFiles::new()
                .with_revision(&head, commit(COMMIT))
                .with_revision(&tag, commit(COMMIT))
                .with_revision(&unrelated, commit(COMMIT)),
            &clock,
            &directory,
            NetworkAccess::Online,
        );
        before.resolve_revision(&head).unwrap();
        before.resolve_revision(&tag).unwrap();
        before.resolve_revision(&unrelated).unwrap();
        clock.advance(Duration::from_secs(1));
        let after = cache(
            InMemoryRemoteRepositoryFiles::new(),
            &clock,
            &directory,
            NetworkAccess::Online,
        );
        let files = InMemoryFileSystem::new().with_file(
            "repo/.github/workflows/ci.yml",
            format!("on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: octo/act/new@{reference}\n"),
        );
        for _ in 0..2 {
            let project =
                discover_directory_selecting(&files, &NoGitRepository, Path::new("repo"), &|_| {
                    true
                })
                .unwrap();
            let project = resolve_references(project, &files, &after).unwrap();
            similar_asserts::assert_eq!(actual: project.unavailable_references()[0].reason, expected: ReferenceUnavailability::RepositoryMissingOrInaccessible);
        }
        let offline = cache(
            InMemoryRemoteRepositoryFiles::new(),
            &clock,
            &directory,
            NetworkAccess::Offline,
        );
        similar_asserts::assert_eq!(actual: offline.resolve_revision(&unrelated), expected: Ok(RevisionResolution::Commit(commit(COMMIT))));
        assert!(!after.upstream().resolutions().contains(&tag));
        if reference == "v1" {
            similar_asserts::assert_eq!(actual: after.upstream().fetches().len(), expected: 4);
        }
        similar_asserts::assert_eq!(actual: after.upstream().resolutions().iter().filter(|revision| **revision == head).count(), expected: 1);
    }
}

#[test]
fn a_cached_ref_miss_and_a_new_file_miss_share_one_current_access_check() {
    let directory = CacheDirectory::new("cached-miss-then-new-path");
    let clock = TestClock::new();
    let head = location("octo", "act", "HEAD", "").revision;
    let tag = location("octo", "act", "v1", "").revision;
    let missing = location("octo", "act", "v2", "").revision;
    let before = cache(
        InMemoryRemoteRepositoryFiles::new()
            .with_revision(&head, commit(COMMIT))
            .with_revision(&tag, commit(COMMIT)),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    before.resolve_revision(&missing).unwrap();
    before.resolve_revision(&tag).unwrap();
    before.resolve_revision(&head).unwrap();
    clock.advance(Duration::from_secs(1));
    let after = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let files = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/act@v2
                  - uses: octo/act/new@v1
        "#},
    );
    let project =
        discover_directory_selecting(&files, &NoGitRepository, Path::new("repo"), &|_| true)
            .unwrap();
    let project = resolve_references(project, &files, &after).unwrap();
    similar_asserts::assert_eq!(
        actual: project.unavailable_references().iter().map(|reference| &reference.reason).collect::<Vec<_>>(),
        expected: [&ReferenceUnavailability::RepositoryMissingOrInaccessible; 2]
    );
    similar_asserts::assert_eq!(actual: after.upstream().resolutions(), expected: [head]);
    similar_asserts::assert_eq!(actual: after.upstream().fetches().len(), expected: 4);
}

#[test]
fn stale_replies_cannot_establish_missing_actions_or_pins() {
    let directory = CacheDirectory::new("stale-evidence");
    let clock = TestClock::new();
    let valid = location("actions", "checkout", "v1", "action.yml");
    let head = location("actions", "checko", "HEAD", "").revision;
    let missing = location("actions", "checko", "old", "").revision;
    let new = location("actions", "checko", "new", "").revision;
    let online = cache(
        InMemoryRemoteRepositoryFiles::new()
            .with_file(
                &valid,
                "name: ok\ndescription: ok\nruns:\n  using: node24\n  main: index.js\n",
            )
            .with_revision(&head, commit(COMMIT)),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let file = pinned(&online, &valid);
    online.fetch_file(&file).unwrap();
    online.resolve_revision(&missing).unwrap();
    for path in ["action.yml", "action.yaml", "Dockerfile", "dockerfile"] {
        online
            .fetch_file(&CommittedFileLocation {
                commit: file.commit.clone(),
                path: format!("gone/{path}"),
            })
            .unwrap();
    }
    online.resolve_revision(&head).unwrap();
    clock.advance(DAY * 2);
    online.resolve_revision(&new).unwrap();
    let files = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checko@old
                  - uses: actions/checko@new
                  - uses: actions/checkout/gone@v1
                  - uses: actions/checkout/gone@v1
                  - uses: actions/checkout@v1
        "#},
    );
    for access in [NetworkAccess::Online, NetworkAccess::Offline] {
        let cached = cache(
            FailingRemote(RemoteRetrievalFailure::UnexpectedStatus { status: 503 }),
            &clock,
            &directory,
            access,
        );
        let discovered =
            discover_directory_selecting(&files, &NoGitRepository, Path::new("repo"), &|_| true)
                .unwrap();
        let project = resolve_references(discovered, &files, &cached).unwrap();
        similar_asserts::assert_eq!(actual: project.unavailable_references().len(),expected: 4);
        for unavailable in project.unavailable_references() {
            match access {
                NetworkAccess::Offline => similar_asserts::assert_eq!(
                    actual: &unavailable.reason,
                    expected: &ReferenceUnavailability::StaleWhileOffline
                ),
                NetworkAccess::Online => assert!(
                    matches!(&unavailable.reason, ReferenceUnavailability::RetrievalFailed{ detail } if detail.contains("503"))
                ),
            }
        }
        let loaded = project.uses_sites()[4].id;
        assert!(project.uses_resolution(loaded).is_some());
        assert!(project.commit_for_pin(loaded).is_none());
        assert!(
            project
                .cached_answers_after_refetch_failure()
                .all(|answer| answer.site == loaded)
        );
        assert!(actionlint::editor_features::uses_rewrites::uses_rewrites(&project).is_empty());
        let rules = actionlint_linter::runner::RuleSet::new()
            .with_rule(actionlint_linter::rules::MissingRepositoryAction)
            .unwrap();
        let report = actionlint_linter::analysis::analyze(&project, &rules);
        assert!(report.diagnostics.is_empty());
        similar_asserts::assert_eq!(actual: report.completeness.notes().len(),expected: if access == NetworkAccess::Online {4}else{3});
    }
}

#[test]
fn offline_resolution_uses_cached_alternatives_after_stale_manifest_misses() {
    let directory = CacheDirectory::new("cached-alternatives");
    let clock = TestClock::new();
    let online = cache(
        InMemoryRemoteRepositoryFiles::new()
            .with_file(
                &location("octo", "act", "v1", "yaml/action.yaml"),
                "name: ok\ndescription: ok\nruns:\n  using: node24\n  main: index.js\n",
            )
            .with_file(
                &location("octo", "act", "v1", "docker/Dockerfile"),
                "FROM alpine\n",
            ),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    let files = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/act/yaml@v1
                  - uses: octo/act/docker@v1
        "#},
    );
    let load = |remote: &dyn RemoteRepositoryFiles| {
        let project =
            discover_directory_selecting(&files, &NoGitRepository, Path::new("repo"), &|_| true)
                .unwrap();
        resolve_references(project, &files, remote).unwrap()
    };
    assert!(load(&online).unavailable_references().is_empty());
    clock.advance(DAY * 2);
    let offline = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Offline,
    );
    let project = load(&offline);
    similar_asserts::assert_eq!(actual: project.uses_sites().len(), expected: 2);
    assert!(
        project
            .uses_sites()
            .iter()
            .all(|site| project.uses_resolution(site.id).is_some())
    );
    assert!(project.unavailable_references().is_empty());
    assert!(
        project
            .uses_sites()
            .iter()
            .all(|site| project.commit_for_pin(site.id).is_none())
    );
}

#[test]
fn offline_mode_reads_recorded_commit_and_accepts_stale_entries() {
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
    similar_asserts::assert_eq!(actual: online.fetch_file(&at_commit), expected: found("warm"));
    clock.advance(DAY * 30);
    let offline = cache(
        InMemoryRemoteRepositoryFiles::new()
            .with_revision(&file.revision, commit(COMMIT))
            .with_file(&file, "never read"),
        &clock,
        &directory,
        NetworkAccess::Offline,
    );
    similar_asserts::assert_eq!(
        actual: offline.resolve_revision(&file.revision),
        expected: Ok(RevisionResolution::StaleCommitWhileOffline(at_commit.commit.commit.clone()))
    );
    similar_asserts::assert_eq!(actual: offline.fetch_file(&at_commit), expected: found("warm"));
    similar_asserts::assert_eq!(
        actual: offline.resolve_revision(&location("octo", "act", "v2", "action.yml").revision),
        expected: Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    );
    similar_asserts::assert_eq!(
        actual: offline.fetch_file(&at(&file, &commit(COMMIT))),
        expected: Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    );
    similar_asserts::assert_eq!(actual: offline.upstream().resolutions(), expected: []);
    similar_asserts::assert_eq!(actual: offline.upstream().fetches(), expected: []);
}

#[test]
fn failed_resolution_falls_back_to_stale_entry() {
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
    similar_asserts::assert_eq!(actual: first.fetch_file(&at_commit), expected: found("stale"));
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
    similar_asserts::assert_eq!(
        actual: failing.resolve_revision(&file.revision),
        expected: Ok(RevisionResolution::ServedFromCacheAfterRefetchFailed {
            cached: CachedRevisionResolution::Commit(at_commit.commit.commit.clone()),
            refetch_failure: unreachable.clone(),
        })
    );
    similar_asserts::assert_eq!(actual: failing.fetch_file(&at_commit), expected: found("stale"));
    similar_asserts::assert_eq!(
        actual: failing.resolve_revision(&location("octo", "act", "v2", "action.yml").revision),
        expected: Err(unreachable.clone())
    );
    similar_asserts::assert_eq!(
        actual: failing.fetch_file(&at(&file, &commit(COMMIT))),
        expected: Err(unreachable)
    );
}

#[test]
fn failed_missing_file_refetch_serves_cached_answer_with_failure() {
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
    similar_asserts::assert_eq!(
        actual: first.fetch_file(&at_commit),
        expected: Ok(RemoteFileContent::NotFound)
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
    similar_asserts::assert_eq!(
        actual: failing.fetch_file(&at_commit),
        expected: Ok(
            RemoteFileContent::CachedNotFoundAfterFailedRefetch {
                refetch_failure: unreachable
            }
        )
    );
}

#[test]
fn offline_analysis_resolves_cached_references_and_reports_others() {
    let directory = CacheDirectory::new("offline-analysis");
    let clock = TestClock::new();
    let manifest = indoc! {r#"
        name: Act
        description: Act
        runs:
          using: node24
          main: index.js
    "#};
    let file = location("octo", "act", "v1", "action.yml");
    let online = cache(
        InMemoryRemoteRepositoryFiles::new().with_file(&file, manifest),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    similar_asserts::assert_eq!(
        actual: online.fetch_file(&pinned(&online, &file)),
        expected: found(manifest)
    );
    let offline = cache(
        InMemoryRemoteRepositoryFiles::new(),
        &clock,
        &directory,
        NetworkAccess::Offline,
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
                  - uses: octo/other@v1
        "#},
    );
    let discovered =
        discover_directory_selecting(&file_system, &NoGitRepository, Path::new("repo"), &|_| true)
            .unwrap();
    let project = resolve_references(discovered, &file_system, &offline).unwrap();
    similar_asserts::assert_eq!(
        actual: project
            .documents()
            .iter()
            .map(|document| document.source().name())
            .collect::<Vec<_>>(),
        expected: [
            "repo/.github/workflows/ci.yml",
            "github.com/octo/act/action.yml@v1"
        ]
    );
    similar_asserts::assert_eq!(
        actual: project
            .unavailable_references()
            .iter()
            .map(|unavailable| (unavailable.reference.as_str(), &unavailable.reason))
            .collect::<Vec<_>>(),
        expected: [(
            "octo/other@v1",
            &ReferenceUnavailability::NotCachedWhileOffline
        )]
    );
    similar_asserts::assert_eq!(actual: offline.upstream().resolutions(), expected: []);
    similar_asserts::assert_eq!(actual: offline.upstream().fetches(), expected: []);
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
fn cache_refetches_and_replaces_unreadable_entry() {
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
    similar_asserts::assert_eq!(actual: first.fetch_file(&at_commit), expected: found("good"));
    let [entry] = entry_files(&directory.0).try_into().unwrap();
    fs::write(&entry, "{not json").unwrap();
    similar_asserts::assert_eq!(actual: first.fetch_file(&at_commit), expected: found("good"));
    similar_asserts::assert_eq!(actual: first.upstream().fetches().len(), expected: 2);
    similar_asserts::assert_eq!(actual: first.fetch_file(&at_commit), expected: found("good"));
    similar_asserts::assert_eq!(actual: first.upstream().fetches().len(), expected: 2);
}

#[test]
fn cache_resolves_short_recorded_commit_again() {
    let directory = CacheDirectory::new("invalid-commit");
    let clock = TestClock::new();
    let file = location("octo", "act", "v1", "action.yml");
    let cached = cache(
        InMemoryRemoteRepositoryFiles::new().with_revision(&file.revision, commit(COMMIT)),
        &clock,
        &directory,
        NetworkAccess::Online,
    );
    similar_asserts::assert_eq!(actual: pinned(&cached, &file), expected: at(&file, &commit(COMMIT)));
    let entries = entry_files(&directory.0);
    let recorded = fs::read_to_string(&entries[0]).unwrap();
    assert!(recorded.contains(COMMIT), "{recorded}");
    fs::write(&entries[0], recorded.replace(COMMIT, "main")).unwrap();
    similar_asserts::assert_eq!(actual: pinned(&cached, &file), expected: at(&file, &commit(COMMIT)));
    similar_asserts::assert_eq!(actual: cached.upstream().resolutions().len(), expected: 2);
}

#[test]
fn unwritable_cache_is_a_typed_failure() {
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
    let written = cached.fetch_file(&at(&file, &commit(COMMIT)));
    let Err(RemoteRetrievalFailure::Cache { .. }) = written else {
        panic!("{written:?}");
    };
    fs::remove_file(&directory.0).unwrap();
}

#[test]
fn unreplaceable_entry_is_a_typed_failure_and_leaves_no_temporary_file() {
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
    let replaced = cached.resolve_revision(&file.revision);
    let Err(RemoteRetrievalFailure::Cache { .. }) = replaced else {
        panic!("{replaced:?}");
    };
    let siblings: Vec<PathBuf> = fs::read_dir(entry.parent().unwrap())
        .unwrap()
        .map(|sibling| sibling.unwrap().path())
        .collect();
    similar_asserts::assert_eq!(actual: siblings, expected: [entry]);
    similar_asserts::assert_eq!(actual: cached.fetch_file(&at_commit), expected: found("text"));
}

#[test]
fn concurrent_writes_of_one_entry_each_receive_fetched_content() {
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
        similar_asserts::assert_eq!(actual: entry_files(&directory.0).len(), expected: 1);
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
fn moved_tag_keeps_every_file_of_one_analysis_at_recorded_commit() {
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
    similar_asserts::assert_eq!(
        actual: warming.fetch_file(&pinned(&warming, &suite)),
        expected: found(SUITE_CALLING_INNER)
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
        discover_directory_selecting(&file_system, &NoGitRepository, Path::new("repo"), &|_| true)
            .unwrap();
    let project = resolve_references(discovered, &file_system, &moved).unwrap();
    let inner_texts: Vec<&str> = project
        .documents()
        .iter()
        .filter(|document| document.source().name().ends_with("inner/action.yml@v1"))
        .map(|document| document.source().text())
        .collect();
    similar_asserts::assert_eq!(actual: inner_texts, expected: [inner_manifest("old")]);
    similar_asserts::assert_eq!(actual: moved.upstream().resolutions(), expected: []);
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
