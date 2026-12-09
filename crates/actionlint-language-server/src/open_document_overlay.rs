use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use actionlint_host_interfaces::{
    DirectoryEntry, DirectoryEntryKind, EntryKindAfterFollowingLinks, FileSystem, FileSystemError,
    GitError, GitIgnoreFileMatches, GitListedFile, GitRecordedMode, GitRepository,
    GitWorkingTreeListing,
};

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
    use actionlint_host_interfaces::{GitFileMode, InMemoryFileSystem, NativeFileSystem};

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
        assert_eq!(read("/repository/a.yml"), Ok("in the editor".to_owned()));
        assert_eq!(read("/repository/b.yml"), Ok("unchanged".to_owned()));
        assert_eq!(read("/repository/new/action.yml"), Ok("unsaved".to_owned()));
        assert!(read("/repository/missing.yml").unwrap_err().is_not_found());
        assert_eq!(
            overlay.read_directory(Path::new("/repository")),
            Ok(vec![
                entry("a.yml", DirectoryEntryKind::File),
                entry("b.yml", DirectoryEntryKind::File),
                entry("new", DirectoryEntryKind::Directory),
            ])
        );
        assert_eq!(
            overlay.read_directory(Path::new("/repository/new")),
            Ok(vec![entry("action.yml", DirectoryEntryKind::File)])
        );
        let kind = |path: &str| overlay.entry_kind(Path::new(path));
        assert_eq!(
            kind("/repository/a.yml"),
            Ok(Some(EntryKindAfterFollowingLinks::File))
        );
        assert_eq!(
            kind("/repository/new"),
            Ok(Some(EntryKindAfterFollowingLinks::Directory))
        );
        assert_eq!(
            kind("/repository"),
            Ok(Some(EntryKindAfterFollowingLinks::Directory))
        );
        assert_eq!(kind("/elsewhere"), Ok(None));
        assert!(
            overlay
                .read_directory(Path::new("/elsewhere"))
                .unwrap_err()
                .is_not_found()
        );
        assert_eq!(overlay.working_directory(), None);
        let resolved = |path: &str| overlay.path_with_symbolic_links_resolved(Path::new(path));
        assert_eq!(
            resolved("/repository/./b.yml"),
            Ok(PathBuf::from("/repository/b.yml"))
        );
        assert_eq!(
            resolved("/repository/new"),
            Ok(PathBuf::from("/repository/new"))
        );
    }

    #[test]
    fn a_directory_that_holds_only_open_documents_resolves_to_its_own_path() {
        let base = NativeFileSystem;
        let missing = std::env::temp_dir().join(format!(
            "actionlint-overlay-without-disk-directory-{}",
            std::process::id()
        ));
        let open_documents =
            BTreeMap::from([(missing.join("unsaved/action.yml"), "unsaved".to_owned())]);
        let overlay = OpenDocumentOverlay {
            base: &base,
            open_documents: &open_documents,
        };
        assert_eq!(
            overlay.path_with_symbolic_links_resolved(&missing.join("unsaved")),
            Ok(missing.join("unsaved"))
        );
        assert!(
            overlay
                .path_with_symbolic_links_resolved(&missing.join("elsewhere"))
                .unwrap_err()
                .is_not_found()
        );
        assert_eq!(
            overlay
                .path_with_symbolic_links_resolved(&std::env::temp_dir())
                .ok(),
            std::fs::canonicalize(std::env::temp_dir()).ok()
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
        assert_eq!(
            overlay.list_files(Path::new("/repository")),
            Ok(GitWorkingTreeListing::Listed(vec![
                listed(".github/workflows/listed.yml", tracked),
                listed(".github/workflows/unsaved.yml", GitRecordedMode::Untracked),
            ]))
        );
        assert_eq!(
            *base.asked_about.lock().unwrap(),
            [vec![
                ".github/workflows/unsaved.yml".to_owned(),
                "ignored/action.yml".to_owned()
            ]]
        );
        assert_eq!(
            overlay.paths_matched_by_ignore_files(
                Path::new("/repository"),
                &["ignored/action.yml".to_owned()]
            ),
            Ok(GitIgnoreFileMatches::Matched(BTreeSet::from([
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
            assert_eq!(overlay.list_files(Path::new("/repository")), Ok(listing));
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
            assert_eq!(
                overlay.list_files(Path::new("/repository")),
                Ok(GitWorkingTreeListing::Listed(vec![listed(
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
        assert_eq!(
            overlay.list_files(Path::new("/elsewhere")),
            Ok(GitWorkingTreeListing::Listed(Vec::new()))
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
        assert_eq!(
            overlay.list_files(Path::new("/repository/.github/workflows/unsaved.yml")),
            Ok(GitWorkingTreeListing::Listed(Vec::new()))
        );
    }
}
