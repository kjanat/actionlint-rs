use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use actionlint::host::DirectoryEntry;
use actionlint::host::GitListedFile;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProjectFileChange {
    TextChanged(PathBuf),
    OpenedOrClosed(PathBuf),
    CreatedOrDeletedOnDisk(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PresenceOnDisk {
    Found,
    Missing,
}

/// What a project read learned from the disk and the open documents, together with what it looked
/// for and didn't find.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ProjectDependencies {
    pub(crate) changed_on_disk: Option<PathBuf>,
    read_files: BTreeSet<PathBuf>,
    looked_up_entries: BTreeMap<PathBuf, PresenceOnDisk>,
    entries_of_directories: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    git_files_of_directories: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
}

fn child_on_the_way_to(directory: &Path, path: &Path) -> Option<PathBuf> {
    let relative = path.strip_prefix(directory).ok()?;
    Some(directory.join(relative.components().next()?))
}

impl ProjectDependencies {
    pub(crate) fn include(&self, change: &ProjectFileChange) -> bool {
        match change {
            ProjectFileChange::TextChanged(path) => self.read_files.contains(path),
            ProjectFileChange::OpenedOrClosed(path) => {
                self.read_files.contains(path) || self.found_no_file_on_disk_at(path)
            }
            ProjectFileChange::CreatedOrDeletedOnDisk(path) => {
                self.read_files.contains(path)
                    || self.looked_up_entries.contains_key(path)
                    || self.found_no_file_on_disk_at(path)
                    || path
                        .parent()
                        .is_some_and(|parent| self.entries_of_directories.contains_key(parent))
                    || self
                        .git_files_of_directories
                        .keys()
                        .any(|directory| path.starts_with(directory))
            }
        }
    }

    fn found_no_file_on_disk_at(&self, path: &Path) -> bool {
        path.ancestors()
            .any(|entry| self.looked_up_entries.get(entry) == Some(&PresenceOnDisk::Missing))
            || self
                .entries_of_directories
                .iter()
                .any(|(directory, entries)| {
                    child_on_the_way_to(directory, path)
                        .is_some_and(|child| !entries.contains(&child))
                })
            || self
                .git_files_of_directories
                .iter()
                .any(|(directory, files)| path.starts_with(directory) && !files.contains(path))
    }
}

#[derive(Debug, Default)]
pub struct ProjectDependencyRecorder {
    dependencies: RefCell<ProjectDependencies>,
}

impl ProjectDependencyRecorder {
    pub(crate) fn into_dependencies(self) -> ProjectDependencies {
        self.dependencies.into_inner()
    }

    pub(crate) fn record_change_on_disk(&self, path: &Path) {
        self.dependencies.borrow_mut().changed_on_disk = Some(path.to_owned());
    }

    pub(crate) fn record_file_read(&self, path: &Path) {
        self.dependencies
            .borrow_mut()
            .read_files
            .insert(path.to_path_buf());
    }

    pub(crate) fn record_lookup(&self, path: &Path, presence: PresenceOnDisk) {
        self.dependencies
            .borrow_mut()
            .looked_up_entries
            .insert(path.to_path_buf(), presence);
    }

    pub(crate) fn record_directory(&self, directory: &Path, entries_on_disk: &[DirectoryEntry]) {
        let entries = entries_on_disk
            .iter()
            .map(|entry| directory.join(&entry.name))
            .collect();
        self.dependencies
            .borrow_mut()
            .entries_of_directories
            .insert(directory.to_path_buf(), entries);
    }

    pub(crate) fn record_git_files(&self, directory: &Path, files_on_disk: &[GitListedFile]) {
        let files = files_on_disk
            .iter()
            .map(|file| directory.join(&file.path))
            .collect();
        self.dependencies
            .borrow_mut()
            .git_files_of_directories
            .insert(directory.to_path_buf(), files);
    }
}
