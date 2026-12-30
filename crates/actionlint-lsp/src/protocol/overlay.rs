use std::cell::Cell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint::host::DirectoryEntry;
use actionlint::host::DirectoryEntryKind;
use actionlint::host::EntryKindAfterFollowingLinks;
use actionlint::host::FileSystem;
use actionlint::host::FileSystemError;
use actionlint::host::FileSystemFailure;
use actionlint::host::GitError;
use actionlint::host::GitIgnoreFileMatches;
use actionlint::host::GitListedFile;
use actionlint::host::GitRecordedMode;
use actionlint::host::GitRepository;
use actionlint::host::GitWorkingTreeListing;

use crate::protocol::project_dependencies::PresenceOnDisk;
use crate::protocol::project_dependencies::ProjectDependencyRecorder;

pub struct RenameScope {
    pub root: PathBuf,
    pub resolved_root: PathBuf,
    pub denied: Cell<Option<FileSystemError>>,
}

pub struct OpenDocumentOverlay<'documents> {
    pub base: &'documents dyn FileSystem,
    pub rename_scope: Option<RenameScope>,
    pub open_documents: &'documents BTreeMap<PathBuf, String>,
    pub dependencies: Option<&'documents ProjectDependencyRecorder>,
}

impl OpenDocumentOverlay<'_> {
    pub fn check_rename_path(&self, path: &Path) -> Result<(), FileSystemError> {
        let Some(scope) = &self.rename_scope else {
            return Ok(());
        };
        // Unsaved documents may have no directory entry yet.
        for ancestor in path
            .ancestors()
            .take_while(|entry| entry.starts_with(&scope.root))
        {
            match self.base.resolve_symbolic_links(ancestor) {
                Ok(resolved) if resolved.starts_with(&scope.resolved_root) => return Ok(()),
                Ok(_) => break,
                Err(error) if error.is_not_found() && self.open_documents.contains_key(path) => {
                    if ancestor == scope.root {
                        return Ok(());
                    }
                }
                Err(error) => return Err(error),
            }
        }
        let error =
            FileSystemError::new(path, FileSystemFailure::Io(io::ErrorKind::PermissionDenied));
        // Discovery can skip unreadable links. A rename must refuse the entire edit.
        scope.denied.set(Some(error.clone()));
        Err(error)
    }

    fn open_children_of(&self, directory: &Path) -> BTreeSet<DirectoryEntry> {
        self.open_documents
            .keys()
            .filter_map(|path| path.strip_prefix(directory).ok())
            .filter_map(|relative| {
                let mut components = relative.components();
                let name = components.next()?.as_os_str().to_str()?.to_owned();
                let kind = if components.next().is_some() {
                    DirectoryEntryKind::Directory
                } else {
                    DirectoryEntryKind::File
                };
                Some(DirectoryEntry { name, kind })
            })
            .collect()
    }

    fn record_lookup(&self, path: &Path, presence: PresenceOnDisk) {
        if let Some(dependencies) = self.dependencies {
            dependencies.record_lookup(path, presence);
        }
    }
}

impl FileSystem for OpenDocumentOverlay<'_> {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        if self.open_documents.contains_key(path) {
            if self.dependencies.is_some() && matches!(self.base.entry_kind(path), Ok(None)) {
                self.record_lookup(path, PresenceOnDisk::Missing);
            }
            return Ok(Some(EntryKindAfterFollowingLinks::File));
        }
        match self.base.entry_kind(path)? {
            Some(kind) => {
                self.record_lookup(path, PresenceOnDisk::Found);
                Ok(Some(kind))
            }
            None => {
                self.record_lookup(path, PresenceOnDisk::Missing);
                Ok((!self.open_children_of(path).is_empty())
                    .then_some(EntryKindAfterFollowingLinks::Directory))
            }
        }
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        if let Some(scope) = &self.rename_scope
            && let Ok(relative) = scope.root.strip_prefix(path)
            && let Some(child) = relative.components().next()
        {
            return Ok(vec![DirectoryEntry {
                name: child.as_os_str().to_string_lossy().into_owned(),
                kind: DirectoryEntryKind::Directory,
            }]);
        }
        let open_children = self.open_children_of(path);
        let base_children = match self.base.read_directory(path) {
            Ok(children) => children,
            Err(error) if error.is_not_found() => {
                self.record_lookup(path, PresenceOnDisk::Missing);
                if open_children.is_empty() {
                    return Err(error);
                }
                Vec::new()
            }
            Err(error) => return Err(error),
        };
        if let Some(dependencies) = self.dependencies {
            dependencies.record_directory(path, &base_children);
        }
        let open_names: BTreeSet<&str> = open_children
            .iter()
            .map(|child| child.name.as_str())
            .collect();
        let mut children: Vec<DirectoryEntry> = base_children
            .into_iter()
            .filter(|child| !open_names.contains(child.name.as_str()))
            .chain(open_children.iter().cloned())
            .collect();
        children.sort();
        Ok(children)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        if let Some(dependencies) = self.dependencies {
            dependencies.record_file_read(path);
        }
        self.check_rename_path(path)?;
        match self.open_documents.get(path) {
            Some(text) => Ok(text.clone()),
            None => self.base.read_text_file(path),
        }
    }

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.base.read_file_bytes(path)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    fn resolve_symbolic_links(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        match self.base.resolve_symbolic_links(path) {
            Err(error) if error.is_not_found() => {
                self.record_lookup(path, PresenceOnDisk::Missing);
                if self.open_children_of(path).is_empty() {
                    Err(error)
                } else {
                    Ok(path.to_path_buf())
                }
            }
            resolved => resolved,
        }
    }
}

pub struct OpenDocumentGitOverlay<'documents> {
    pub base: &'documents dyn GitRepository,
    pub open_documents: &'documents BTreeMap<PathBuf, String>,
    pub dependencies: Option<&'documents ProjectDependencyRecorder>,
}

impl OpenDocumentGitOverlay<'_> {
    fn open_repository_paths_below(&self, directory: &Path) -> Vec<String> {
        self.open_documents
            .keys()
            .filter_map(|path| path.strip_prefix(directory).ok())
            .filter_map(|relative| {
                relative
                    .components()
                    .map(|component| component.as_os_str().to_str())
                    .collect::<Option<Vec<&str>>>()
            })
            .filter(|components| !components.is_empty())
            .map(|components| components.join("/"))
            .collect()
    }
}

impl GitRepository for OpenDocumentGitOverlay<'_> {
    fn list_files(&self, directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        let mut files = match self.base.list_files(directory)? {
            GitWorkingTreeListing::Listed(files) => files,
            unlisted @ (GitWorkingTreeListing::NotInsideWorkingTree
            | GitWorkingTreeListing::GitUnavailable) => return Ok(unlisted),
        };
        if let Some(dependencies) = self.dependencies {
            dependencies.record_git_files(directory, &files);
        }
        let listed: BTreeSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
        let unlisted: Vec<String> = self
            .open_repository_paths_below(directory)
            .into_iter()
            .filter(|path| !listed.contains(path.as_str()))
            .collect();
        if unlisted.is_empty() {
            return Ok(GitWorkingTreeListing::Listed(files));
        }
        let ignored = match self.base.git_ignored_paths(directory, &unlisted)? {
            GitIgnoreFileMatches::Matched(ignored) => ignored,
            GitIgnoreFileMatches::NotInsideWorkingTree | GitIgnoreFileMatches::GitUnavailable => {
                BTreeSet::new()
            }
        };
        files.extend(
            unlisted
                .into_iter()
                .filter(|path| !ignored.contains(path))
                .map(|path| GitListedFile {
                    path,
                    recorded_mode: GitRecordedMode::Untracked,
                }),
        );
        files.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(GitWorkingTreeListing::Listed(files))
    }

    fn git_ignored_paths(
        &self,
        directory: &Path,
        paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        self.base.git_ignored_paths(directory, paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint::host::FileSystemFailure;
    use actionlint::host::GitFileMode;
    use actionlint::memory::InMemoryFileSystem;

    use crate::protocol::project_dependencies::ProjectFileChange;

    fn entry(name: &str, kind: DirectoryEntryKind) -> DirectoryEntry {
        DirectoryEntry {
            name: name.to_owned(),
            kind,
        }
    }

    #[test]
    fn open_documents_replace_and_extend_files_below_them() {
        let base = InMemoryFileSystem::new()
            .with_file("/repository/a.yml", "on disk")
            .with_file("/repository/b.yml", "unchanged");
        let open_documents = BTreeMap::from([
            (
                PathBuf::from("/repository/a.yml"),
                "in the editor".to_owned(),
            ),
            (
                PathBuf::from("/repository/new/action.yml"),
                "unsaved".to_owned(),
            ),
        ]);
        let overlay = OpenDocumentOverlay {
            rename_scope: None,
            base: &base,
            open_documents: &open_documents,
            dependencies: None,
        };
        let read = |path: &str| overlay.read_text_file(Path::new(path));
        similar_asserts::assert_eq!(actual: read("/repository/a.yml"), expected: Ok("in the editor".to_owned()));
        similar_asserts::assert_eq!(actual: read("/repository/b.yml"), expected: Ok("unchanged".to_owned()));
        similar_asserts::assert_eq!(actual: read("/repository/new/action.yml"), expected: Ok("unsaved".to_owned()));
        assert!(read("/repository/missing.yml").unwrap_err().is_not_found());
        similar_asserts::assert_eq!(
            actual: overlay
                .read_file_bytes(Path::new("/repository/b.yml"))
                .map_err(|error| error.kind()),
            expected: Ok(b"unchanged".to_vec())
        );
        similar_asserts::assert_eq!(
            actual: overlay.read_directory(Path::new("/repository")),
            expected: Ok(vec![
                entry("a.yml", DirectoryEntryKind::File),
                entry("b.yml", DirectoryEntryKind::File),
                entry("new", DirectoryEntryKind::Directory),
            ])
        );
        similar_asserts::assert_eq!(
            actual: overlay.read_directory(Path::new("/repository/new")),
            expected: Ok(vec![entry("action.yml", DirectoryEntryKind::File)])
        );
        let kind = |path: &str| overlay.entry_kind(Path::new(path));
        similar_asserts::assert_eq!(
            actual: kind("/repository/a.yml"),
            expected: Ok(Some(EntryKindAfterFollowingLinks::File))
        );
        similar_asserts::assert_eq!(
            actual: kind("/repository/new"),
            expected: Ok(Some(EntryKindAfterFollowingLinks::Directory))
        );
        similar_asserts::assert_eq!(
            actual: kind("/repository"),
            expected: Ok(Some(EntryKindAfterFollowingLinks::Directory))
        );
        similar_asserts::assert_eq!(actual: kind("/elsewhere"), expected: Ok(None));
        assert!(
            overlay
                .read_directory(Path::new("/elsewhere"))
                .unwrap_err()
                .is_not_found()
        );
        similar_asserts::assert_eq!(actual: overlay.working_directory(), expected: None);
        let resolve = |path: &str| overlay.resolve_symbolic_links(Path::new(path));
        similar_asserts::assert_eq!(
            actual: resolve("/repository/./b.yml"),
            expected: Ok(PathBuf::from("/repository/b.yml"))
        );
        similar_asserts::assert_eq!(
            actual: resolve("/repository/new"),
            expected: Ok(PathBuf::from("/repository/new"))
        );
    }

    struct FileSystemThatResolvesOnlyWhatExists(InMemoryFileSystem);

    impl FileSystem for FileSystemThatResolvesOnlyWhatExists {
        fn entry_kind(
            &self,
            path: &Path,
        ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
            self.0.entry_kind(path)
        }

        fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
            self.0.read_directory(path)
        }

        fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
            self.0.read_text_file(path)
        }

        fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
            self.0.read_file_bytes(path)
        }

        fn working_directory(&self) -> Option<PathBuf> {
            self.0.working_directory()
        }

        fn resolve_symbolic_links(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
            match self.0.entry_kind(path)? {
                Some(_) => self.0.resolve_symbolic_links(path),
                None => Err(FileSystemError::new(
                    path,
                    FileSystemFailure::Io(io::ErrorKind::NotFound),
                )),
            }
        }
    }

    #[test]
    fn a_directory_that_holds_only_open_documents_resolves_to_its_own_path() {
        let base = FileSystemThatResolvesOnlyWhatExists(
            InMemoryFileSystem::new().with_file("/repository/on-disk/action.yml", "on disk"),
        );
        let open_documents = BTreeMap::from([(
            PathBuf::from("/repository/unsaved/action.yml"),
            "unsaved".to_owned(),
        )]);
        let overlay = OpenDocumentOverlay {
            rename_scope: None,
            base: &base,
            open_documents: &open_documents,
            dependencies: None,
        };
        let resolve = |path: &str| {
            overlay
                .resolve_symbolic_links(Path::new(path))
                .map_err(|error| error.is_not_found())
        };
        similar_asserts::assert_eq!(
            actual: [
                resolve("/repository/unsaved"),
                resolve("/repository/on-disk"),
                resolve("/repository/elsewhere"),
            ],
            expected: [
                Ok(PathBuf::from("/repository/unsaved")),
                Ok(PathBuf::from("/repository/on-disk")),
                Err(true),
            ]
        );
    }

    #[test]
    fn dependencies_hold_each_answer_that_a_file_change_can_alter() {
        let base = FileSystemThatResolvesOnlyWhatExists(
            InMemoryFileSystem::new()
                .with_file("/repository/listed/action.yml", "")
                .with_file("/repository/found.yml", "")
                .with_file("/repository/read.yml", ""),
        );
        let open_documents = BTreeMap::from(
            ["/repository/unsaved.yml", "/repository/new/action.yml"]
                .map(|path| (PathBuf::from(path), String::new())),
        );
        let recorder = ProjectDependencyRecorder::default();
        let overlay = OpenDocumentOverlay {
            rename_scope: None,
            base: &base,
            open_documents: &open_documents,
            dependencies: Some(&recorder),
        };
        for path in ["found.yml", "missing", "unsaved.yml"] {
            overlay
                .entry_kind(&Path::new("/repository").join(path))
                .unwrap();
        }
        overlay
            .read_directory(Path::new("/repository/listed"))
            .unwrap();
        overlay
            .read_directory(Path::new("/repository/absent"))
            .unwrap_err();
        overlay
            .read_text_file(Path::new("/repository/read.yml"))
            .unwrap();
        overlay
            .resolve_symbolic_links(Path::new("/repository/new"))
            .unwrap();
        overlay
            .resolve_symbolic_links(Path::new("/repository/gone"))
            .unwrap_err();
        let dependencies = recorder.into_dependencies();
        let altered_by = |change: fn(PathBuf) -> ProjectFileChange| {
            [
                "found.yml",
                "missing",
                "missing/below.yml",
                "unsaved.yml",
                "listed/action.yml",
                "listed/second.yml",
                "absent/action.yml",
                "read.yml",
                "new/action.yml",
                "gone/action.yml",
                "unasked.yml",
            ]
            .into_iter()
            .filter(|path| dependencies.include(&change(Path::new("/repository").join(path))))
            .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(
            actual: [
                altered_by(ProjectFileChange::TextChanged),
                altered_by(ProjectFileChange::OpenedOrClosed),
                altered_by(ProjectFileChange::CreatedOrDeletedOnDisk),
            ],
            expected: [
                vec!["read.yml"],
                vec![
                    "missing",
                    "missing/below.yml",
                    "unsaved.yml",
                    "listed/second.yml",
                    "absent/action.yml",
                    "read.yml",
                    "new/action.yml",
                    "gone/action.yml",
                ],
                vec![
                    "found.yml",
                    "missing",
                    "missing/below.yml",
                    "unsaved.yml",
                    "listed/action.yml",
                    "listed/second.yml",
                    "absent/action.yml",
                    "read.yml",
                    "new/action.yml",
                    "gone/action.yml",
                ],
            ]
        );
    }

    struct ScriptedGitRepository {
        listing: GitWorkingTreeListing,
        ignore_matches: GitIgnoreFileMatches,
        asked_about: std::sync::Mutex<Vec<Vec<String>>>,
    }

    impl GitRepository for ScriptedGitRepository {
        fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
            Ok(self.listing.clone())
        }

        fn git_ignored_paths(
            &self,
            _directory: &Path,
            paths: &[String],
        ) -> Result<GitIgnoreFileMatches, GitError> {
            self.asked_about.lock().unwrap().push(paths.to_vec());
            Ok(self.ignore_matches.clone())
        }
    }

    fn listed_file(path: &str, recorded_mode: GitRecordedMode) -> GitListedFile {
        GitListedFile {
            path: path.to_owned(),
            recorded_mode,
        }
    }

    fn scripted_git_repository(
        listing: GitWorkingTreeListing,
        ignore_matches: GitIgnoreFileMatches,
    ) -> ScriptedGitRepository {
        ScriptedGitRepository {
            listing,
            ignore_matches,
            asked_about: std::sync::Mutex::new(Vec::new()),
        }
    }

    #[test]
    fn open_documents_join_git_listing_unless_git_ignores_them() {
        let tracked = GitRecordedMode::Tracked(GitFileMode::RegularFile);
        let open_documents = BTreeMap::from(
            [
                "/repository/.github/workflows/listed.yml",
                "/repository/.github/workflows/unsaved.yml",
                "/repository/ignored/action.yml",
                "/elsewhere/action.yml",
            ]
            .map(|path| (PathBuf::from(path), String::new())),
        );
        let base = scripted_git_repository(
            GitWorkingTreeListing::Listed(vec![listed_file(
                ".github/workflows/listed.yml",
                tracked,
            )]),
            GitIgnoreFileMatches::Matched(BTreeSet::from(["ignored/action.yml".to_owned()])),
        );
        let overlay = OpenDocumentGitOverlay {
            base: &base,
            open_documents: &open_documents,
            dependencies: None,
        };
        similar_asserts::assert_eq!(
            actual: overlay.list_files(Path::new("/repository")),
            expected: Ok(GitWorkingTreeListing::Listed(vec![
                listed_file(".github/workflows/listed.yml", tracked),
                listed_file(".github/workflows/unsaved.yml", GitRecordedMode::Untracked),
            ]))
        );
        similar_asserts::assert_eq!(
            actual: *base.asked_about.lock().unwrap(),
            expected: [vec![
                ".github/workflows/unsaved.yml".to_owned(),
                "ignored/action.yml".to_owned()
            ]]
        );
        similar_asserts::assert_eq!(
            actual: overlay.git_ignored_paths(
                Path::new("/repository"),
                &["ignored/action.yml".to_owned()]
            ),
            expected: Ok(GitIgnoreFileMatches::Matched(BTreeSet::from([
                "ignored/action.yml".to_owned()
            ])))
        );
    }

    #[test]
    fn a_listing_without_open_documents_or_outside_git_passes_through() {
        let open_documents = BTreeMap::from([(
            PathBuf::from("/repository/.github/workflows/unsaved.yml"),
            String::new(),
        )]);
        for listing in [
            GitWorkingTreeListing::NotInsideWorkingTree,
            GitWorkingTreeListing::GitUnavailable,
        ] {
            let base =
                scripted_git_repository(listing.clone(), GitIgnoreFileMatches::GitUnavailable);
            let overlay = OpenDocumentGitOverlay {
                base: &base,
                open_documents: &open_documents,
                dependencies: None,
            };
            similar_asserts::assert_eq!(actual: overlay.list_files(Path::new("/repository")), expected: Ok(listing));
        }
        for ignore_matches in [
            GitIgnoreFileMatches::NotInsideWorkingTree,
            GitIgnoreFileMatches::GitUnavailable,
        ] {
            let base =
                scripted_git_repository(GitWorkingTreeListing::Listed(Vec::new()), ignore_matches);
            let overlay = OpenDocumentGitOverlay {
                base: &base,
                open_documents: &open_documents,
                dependencies: None,
            };
            similar_asserts::assert_eq!(
                actual: overlay.list_files(Path::new("/repository")),
                expected: Ok(GitWorkingTreeListing::Listed(vec![listed_file(
                    ".github/workflows/unsaved.yml",
                    GitRecordedMode::Untracked
                )]))
            );
        }
        let base = scripted_git_repository(
            GitWorkingTreeListing::Listed(Vec::new()),
            GitIgnoreFileMatches::GitUnavailable,
        );
        let overlay = OpenDocumentGitOverlay {
            base: &base,
            open_documents: &open_documents,
            dependencies: None,
        };
        similar_asserts::assert_eq!(
            actual: overlay.list_files(Path::new("/elsewhere")),
            expected: Ok(GitWorkingTreeListing::Listed(Vec::new()))
        );
        assert!(base.asked_about.lock().unwrap().is_empty());
        let base = scripted_git_repository(
            GitWorkingTreeListing::Listed(Vec::new()),
            GitIgnoreFileMatches::GitUnavailable,
        );
        let overlay = OpenDocumentGitOverlay {
            base: &base,
            open_documents: &open_documents,
            dependencies: None,
        };
        similar_asserts::assert_eq!(
            actual: overlay.list_files(Path::new("/repository/.github/workflows/unsaved.yml")),
            expected: Ok(GitWorkingTreeListing::Listed(Vec::new()))
        );
    }
}
