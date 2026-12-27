use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint_project_loading::host_ports::DirectoryEntry;
use actionlint_project_loading::host_ports::DirectoryEntryKind;
use actionlint_project_loading::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::GitError;
use actionlint_project_loading::host_ports::GitIgnoreFileMatches;
use actionlint_project_loading::host_ports::GitListedFile;
use actionlint_project_loading::host_ports::GitRecordedMode;
use actionlint_project_loading::host_ports::GitRepository;
use actionlint_project_loading::host_ports::GitWorkingTreeListing;

pub struct OpenDocumentOverlay<'documents> {
    pub base: &'documents dyn FileSystem,
    pub open_documents: &'documents BTreeMap<PathBuf, String>,
}

impl OpenDocumentOverlay<'_> {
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
}

impl FileSystem for OpenDocumentOverlay<'_> {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        if self.open_documents.contains_key(path) {
            return Ok(Some(EntryKindAfterFollowingLinks::File));
        }
        match self.base.entry_kind(path)? {
            Some(kind) => Ok(Some(kind)),
            None => Ok((!self.open_children_of(path).is_empty())
                .then_some(EntryKindAfterFollowingLinks::Directory)),
        }
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        let open_children = self.open_children_of(path);
        let base_children = match self.base.read_directory(path) {
            Ok(children) => children,
            Err(error) if error.is_not_found() && !open_children.is_empty() => Vec::new(),
            Err(error) => return Err(error),
        };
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

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        match self.base.path_with_symbolic_links_resolved(path) {
            Err(error) if error.is_not_found() && !self.open_children_of(path).is_empty() => {
                Ok(path.to_path_buf())
            }
            resolved => resolved,
        }
    }
}

pub struct OpenDocumentGitOverlay<'documents> {
    pub base: &'documents dyn GitRepository,
    pub open_documents: &'documents BTreeMap<PathBuf, String>,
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
        let listed: BTreeSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
        let unlisted: Vec<String> = self
            .open_repository_paths_below(directory)
            .into_iter()
            .filter(|path| !listed.contains(path.as_str()))
            .collect();
        if unlisted.is_empty() {
            return Ok(GitWorkingTreeListing::Listed(files));
        }
        let ignored = match self
            .base
            .paths_matched_by_ignore_files(directory, &unlisted)?
        {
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

    fn paths_matched_by_ignore_files(
        &self,
        directory: &Path,
        paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        self.base.paths_matched_by_ignore_files(directory, paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_project_loading::host_ports::FileSystemFailure;
    use actionlint_project_loading::host_ports::GitFileMode;
    use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;

    fn entry(name: &str, kind: DirectoryEntryKind) -> DirectoryEntry {
        DirectoryEntry {
            name: name.to_owned(),
            kind,
        }
    }

    #[test]
    fn open_documents_replace_and_extend_the_files_below_them() {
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
            base: &base,
            open_documents: &open_documents,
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
        let resolved = |path: &str| overlay.path_with_symbolic_links_resolved(Path::new(path));
        similar_asserts::assert_eq!(
            actual: resolved("/repository/./b.yml"),
            expected: Ok(PathBuf::from("/repository/b.yml"))
        );
        similar_asserts::assert_eq!(
            actual: resolved("/repository/new"),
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

        fn path_with_symbolic_links_resolved(
            &self,
            path: &Path,
        ) -> Result<PathBuf, FileSystemError> {
            match self.0.entry_kind(path)? {
                Some(_) => self.0.path_with_symbolic_links_resolved(path),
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
            base: &base,
            open_documents: &open_documents,
        };
        let resolved = |path: &str| {
            overlay
                .path_with_symbolic_links_resolved(Path::new(path))
                .map_err(|error| error.is_not_found())
        };
        similar_asserts::assert_eq!(
            actual: [
                resolved("/repository/unsaved"),
                resolved("/repository/on-disk"),
                resolved("/repository/elsewhere"),
            ],
            expected: [
                Ok(PathBuf::from("/repository/unsaved")),
                Ok(PathBuf::from("/repository/on-disk")),
                Err(true),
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

        fn paths_matched_by_ignore_files(
            &self,
            _directory: &Path,
            paths: &[String],
        ) -> Result<GitIgnoreFileMatches, GitError> {
            self.asked_about.lock().unwrap().push(paths.to_vec());
            Ok(self.ignore_matches.clone())
        }
    }

    fn listed(path: &str, recorded_mode: GitRecordedMode) -> GitListedFile {
        GitListedFile {
            path: path.to_owned(),
            recorded_mode,
        }
    }

    fn scripted(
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
    fn open_documents_join_the_git_listing_unless_git_ignores_them() {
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
        let base = scripted(
            GitWorkingTreeListing::Listed(vec![listed(".github/workflows/listed.yml", tracked)]),
            GitIgnoreFileMatches::Matched(BTreeSet::from(["ignored/action.yml".to_owned()])),
        );
        let overlay = OpenDocumentGitOverlay {
            base: &base,
            open_documents: &open_documents,
        };
        similar_asserts::assert_eq!(
            actual: overlay.list_files(Path::new("/repository")),
            expected: Ok(GitWorkingTreeListing::Listed(vec![
                listed(".github/workflows/listed.yml", tracked),
                listed(".github/workflows/unsaved.yml", GitRecordedMode::Untracked),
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
            actual: overlay.paths_matched_by_ignore_files(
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
            let base = scripted(listing.clone(), GitIgnoreFileMatches::GitUnavailable);
            let overlay = OpenDocumentGitOverlay {
                base: &base,
                open_documents: &open_documents,
            };
            similar_asserts::assert_eq!(actual: overlay.list_files(Path::new("/repository")), expected: Ok(listing));
        }
        for ignore_matches in [
            GitIgnoreFileMatches::NotInsideWorkingTree,
            GitIgnoreFileMatches::GitUnavailable,
        ] {
            let base = scripted(GitWorkingTreeListing::Listed(Vec::new()), ignore_matches);
            let overlay = OpenDocumentGitOverlay {
                base: &base,
                open_documents: &open_documents,
            };
            similar_asserts::assert_eq!(
                actual: overlay.list_files(Path::new("/repository")),
                expected: Ok(GitWorkingTreeListing::Listed(vec![listed(
                    ".github/workflows/unsaved.yml",
                    GitRecordedMode::Untracked
                )]))
            );
        }
        let base = scripted(
            GitWorkingTreeListing::Listed(Vec::new()),
            GitIgnoreFileMatches::GitUnavailable,
        );
        let overlay = OpenDocumentGitOverlay {
            base: &base,
            open_documents: &open_documents,
        };
        similar_asserts::assert_eq!(
            actual: overlay.list_files(Path::new("/elsewhere")),
            expected: Ok(GitWorkingTreeListing::Listed(Vec::new()))
        );
        assert!(base.asked_about.lock().unwrap().is_empty());
        let base = scripted(
            GitWorkingTreeListing::Listed(Vec::new()),
            GitIgnoreFileMatches::GitUnavailable,
        );
        let overlay = OpenDocumentGitOverlay {
            base: &base,
            open_documents: &open_documents,
        };
        similar_asserts::assert_eq!(
            actual: overlay.list_files(Path::new("/repository/.github/workflows/unsaved.yml")),
            expected: Ok(GitWorkingTreeListing::Listed(Vec::new()))
        );
    }
}
