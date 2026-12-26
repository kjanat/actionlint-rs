use std::io;
use std::path::Path;
use std::path::PathBuf;

use crate::host_ports::DirectoryEntry;
use crate::host_ports::EntryKindAfterFollowingLinks;
use crate::host_ports::FileSystem;
use crate::host_ports::FileSystemError;
use crate::host_ports::FileSystemFailure;

/// The host of an editor whose workspace folders cannot be read. Each folder is an empty directory,
/// and nothing else exists. The open documents of the editor stand in front of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyWorkspaceFolders<'roots> {
    roots: &'roots [PathBuf],
}

impl<'roots> EmptyWorkspaceFolders<'roots> {
    pub fn new(roots: &'roots [PathBuf]) -> Self {
        Self { roots }
    }

    fn is_root(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| root == path)
    }

    fn failure_of_a_file_read(&self, path: &Path) -> io::ErrorKind {
        if self.is_root(path) {
            io::ErrorKind::IsADirectory
        } else {
            io::ErrorKind::NotFound
        }
    }
}

impl FileSystem for EmptyWorkspaceFolders<'_> {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        Ok(self
            .is_root(path)
            .then_some(EntryKindAfterFollowingLinks::Directory))
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        if self.is_root(path) {
            Ok(Vec::new())
        } else {
            Err(FileSystemError::new(
                path,
                FileSystemFailure::Io(io::ErrorKind::NotFound),
            ))
        }
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        Err(FileSystemError::new(
            path,
            FileSystemFailure::Io(self.failure_of_a_file_read(path)),
        ))
    }

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        Err(self.failure_of_a_file_read(path).into())
    }

    fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        Ok(path.to_path_buf())
    }
}
