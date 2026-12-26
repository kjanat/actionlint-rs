use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use crate::host_ports::DirectoryEntry;
use crate::host_ports::DirectoryEntryKind;
use crate::host_ports::EntryKindAfterFollowingLinks;
use crate::host_ports::FileSystem;
use crate::host_ports::FileSystemError;
use crate::host_ports::FileSystemFailure;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InMemoryFileSystem {
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl InMemoryFileSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_file(self, path: &str, text: impl Into<String>) -> Self {
        self.with_file_of_bytes(path, text.into())
    }

    pub fn with_file_of_bytes(mut self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) -> Self {
        self.files.insert(normalized(path.as_ref()), bytes.into());
        self
    }

    fn bytes_of(&self, path: &Path) -> Result<&[u8], io::ErrorKind> {
        let path = normalized(path);
        if let Some(bytes) = self.files.get(&path) {
            Ok(bytes)
        } else if self.children_of(&path).is_empty() {
            Err(io::ErrorKind::NotFound)
        } else {
            Err(io::ErrorKind::IsADirectory)
        }
    }

    fn children_of(&self, directory: &Path) -> BTreeSet<DirectoryEntry> {
        self.files
            .keys()
            .filter(|file| file.has_root() == directory.has_root())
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
        let bytes = self
            .bytes_of(path)
            .map_err(|kind| FileSystemError::new(path, FileSystemFailure::Io(kind)))?;
        String::from_utf8(bytes.to_vec())
            .map_err(|_| FileSystemError::new(path, FileSystemFailure::TextIsNotUtf8))
    }

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        Ok(self.bytes_of(path)?.to_vec())
    }

    fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        Ok(normalized(path))
    }
}
