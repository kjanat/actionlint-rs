use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use actionlint_project_loading::host_ports::DirectoryEntry;
use actionlint_project_loading::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_loading::hosts_without_effects::NoGitRepository;
use actionlint_project_loading::loading::DiscoveryError;
use actionlint_project_loading::loading::RequestedFileInProjectRoot;
use actionlint_project_loading::loading::RequestedPathsInProjectRoot;
use actionlint_project_loading::loading::discover_requested_paths;
use actionlint_project_model::cancellation::AnalysisCancellation;
use actionlint_project_model::cancellation::AnalysisCancellationRequester;
use actionlint_project_model::cancellation::AnalysisCancelled;

struct CancelsOnFirstRead {
    inner: InMemoryFileSystem,
    requester: AnalysisCancellationRequester,
    reads: AtomicUsize,
}

impl CancelsOnFirstRead {
    fn new() -> Self {
        Self {
            inner: InMemoryFileSystem::new()
                .with_file("repo/.git/HEAD", "")
                .with_file("repo/.github/workflows/a.yml", "on: push\n")
                .with_file("repo/.github/workflows/b.yml", "on: push\n")
                .with_file("repo/.github/workflows/c.yml", "on: push\n"),
            requester: AnalysisCancellationRequester::new(),
            reads: AtomicUsize::new(0),
        }
    }

    fn discover(&self, requested: &RequestedPathsInProjectRoot) -> Result<usize, DiscoveryError> {
        discover_requested_paths(
            self,
            &NoGitRepository,
            Path::new("repo"),
            requested,
            &|_| true,
            &self.requester.cancellation(),
        )
        .map(|project| project.documents().count())
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl FileSystem for CancelsOnFirstRead {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        self.inner.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.inner.read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.requester.request_cancellation();
        self.inner.read_text_file(path)
    }

    fn read_file_bytes(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.read_text_file(path)
            .map(String::into_bytes)
            .map_err(std::io::Error::other)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        self.inner.working_directory()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.inner.path_with_symbolic_links_resolved(path)
    }
}

fn whole_root() -> RequestedPathsInProjectRoot {
    RequestedPathsInProjectRoot {
        directories: vec![String::new()],
        files: Vec::new(),
    }
}

fn named_workflows() -> RequestedPathsInProjectRoot {
    RequestedPathsInProjectRoot {
        directories: Vec::new(),
        files: ["a.yml", "b.yml"]
            .map(|name| RequestedFileInProjectRoot {
                location: PathBuf::from(format!("repo/.github/workflows/{name}")),
                repository_path: format!(".github/workflows/{name}"),
            })
            .to_vec(),
    }
}

#[test]
fn a_cancellation_during_discovery_stops_it_before_the_next_document() {
    let cancelled = Err(DiscoveryError::Cancelled(AnalysisCancelled));
    let file_system = CancelsOnFirstRead::new();
    similar_asserts::assert_eq!(actual: file_system.discover(&whole_root()), expected: cancelled);
    similar_asserts::assert_eq!(actual: file_system.reads(), expected: 1);
    let file_system = CancelsOnFirstRead::new();
    similar_asserts::assert_eq!(actual: file_system.discover(&named_workflows()), expected: cancelled);
    similar_asserts::assert_eq!(actual: file_system.reads(), expected: 1);
}

#[test]
fn a_cancellation_before_discovery_reads_nothing() {
    let file_system = CancelsOnFirstRead::new();
    file_system.requester.request_cancellation();
    similar_asserts::assert_eq!(
        actual: file_system.discover(&whole_root()),
        expected: Err(DiscoveryError::Cancelled(AnalysisCancelled))
    );
    similar_asserts::assert_eq!(actual: file_system.reads(), expected: 0);
}

#[test]
fn the_never_cancelled_value_discovers_every_document() {
    let file_system = CancelsOnFirstRead::new();
    similar_asserts::assert_eq!(
        actual: discover_requested_paths(
            &file_system,
            &NoGitRepository,
            Path::new("repo"),
            &whole_root(),
            &|_| true,
            &AnalysisCancellation::never_cancelled(),
        )
        .map(|project| project.documents().count()),
        expected: Ok(3)
    );
}
