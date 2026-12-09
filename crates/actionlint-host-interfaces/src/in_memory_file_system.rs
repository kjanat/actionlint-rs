use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::file_system::{
    DirectoryEntry, DirectoryEntryKind, EntryKindAfterFollowingLinks, FileSystem, FileSystemError,
    FileSystemFailure,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InMemoryFileSystem {
    files: BTreeMap<PathBuf, String>,
}

impl InMemoryFileSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_file(mut self, path: &str, text: impl Into<String>) -> Self {
        self.files.insert(normalized(Path::new(path)), text.into());
        self
    }

    fn children_of(&self, directory: &Path) -> BTreeSet<DirectoryEntry> {
        self.files
            .keys()
            .filter_map(|file| file.strip_prefix(directory).ok())
            .filter_map(|relative| {
                let mut components = relative.components();
                let first = components
                    .next()?
                    .as_os_str()
                    .to_string_lossy()
                    .into_owned();
                let kind = if components.next().is_some() {
                    DirectoryEntryKind::Directory
                } else {
                    DirectoryEntryKind::File
                };
                Some(DirectoryEntry { name: first, kind })
            })
            .collect()
    }
}

fn normalized(path: &Path) -> PathBuf {
    path.components()
        .filter(|component| *component != Component::CurDir)
        .collect()
}

fn not_found(path: &Path) -> FileSystemError {
    FileSystemError::new(path, FileSystemFailure::Io(io::ErrorKind::NotFound))
}

impl FileSystem for InMemoryFileSystem {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        let path = normalized(path);
        if self.files.contains_key(&path) {
            return Ok(Some(EntryKindAfterFollowingLinks::File));
        }
        Ok(
            (!self.children_of(&path).is_empty())
                .then_some(EntryKindAfterFollowingLinks::Directory),
        )
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        let normalized_path = normalized(path);
        if self.files.contains_key(&normalized_path) {
            return Err(FileSystemError::new(
                path,
                FileSystemFailure::Io(io::ErrorKind::NotADirectory),
            ));
        }
        let children = self.children_of(&normalized_path);
        if children.is_empty() {
            return Err(not_found(path));
        }
        Ok(children.into_iter().collect())
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        let normalized_path = normalized(path);
        if let Some(text) = self.files.get(&normalized_path) {
            return Ok(text.clone());
        }
        if self.children_of(&normalized_path).is_empty() {
            Err(not_found(path))
        } else {
            Err(FileSystemError::new(
                path,
                FileSystemFailure::Io(io::ErrorKind::IsADirectory),
            ))
        }
    }

    fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        Ok(normalized(path))
    }
}
