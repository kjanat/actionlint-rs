use std::error::Error;
use std::fmt;
use std::io;
use std::path::Path;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntryKindAfterFollowingLinks {
    File,
    Directory,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DirectoryEntryKind {
    File,
    Directory,
    SymbolicLink,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DirectoryEntry {
    pub name: String,
    pub kind: DirectoryEntryKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSystemFailure {
    Io(io::ErrorKind),
    TextIsNotUtf8,
    EntryNameIsNotUtf8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSystemError {
    pub path: PathBuf,
    pub failure: FileSystemFailure,
}

impl FileSystemError {
    pub fn new(path: &Path, failure: FileSystemFailure) -> Self {
        Self {
            path: path.to_path_buf(),
            failure,
        }
    }

    pub fn is_not_found(&self) -> bool {
        self.failure == FileSystemFailure::Io(io::ErrorKind::NotFound)
    }
}

impl fmt::Display for FileSystemError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        match self.failure {
            FileSystemFailure::Io(kind) => write!(formatter, "{path}: {kind}"),
            FileSystemFailure::TextIsNotUtf8 => {
                write!(formatter, "{path}: the file is not UTF-8 text")
            }
            FileSystemFailure::EntryNameIsNotUtf8 => {
                write!(
                    formatter,
                    "{path}: the directory holds a name that is not UTF-8"
                )
            }
        }
    }
}

impl Error for FileSystemError {}

pub trait FileSystem {
    /// Follows symbolic links and returns the kind of the entry at the end of the chain.
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError>;

    /// Does not follow symbolic links, and returns each link as
    /// [`DirectoryEntryKind::SymbolicLink`].
    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError>;

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError>;

    /// The error keeps the text of the operating system, such as
    /// `No such file or directory (os error 2)`.
    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>>;

    fn working_directory(&self) -> Option<PathBuf>;

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError>;
}
