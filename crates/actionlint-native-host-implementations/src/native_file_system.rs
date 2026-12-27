use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint_project_loading::host_ports::DirectoryEntry;
use actionlint_project_loading::host_ports::DirectoryEntryKind;
use actionlint_project_loading::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::FileSystemFailure;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NativeFileSystem;

fn input_output_error(path: &Path, error: &io::Error) -> FileSystemError {
    FileSystemError::new(path, FileSystemFailure::Io(error.kind()))
}

fn entry_kind_after_following_links(metadata: &fs::Metadata) -> EntryKindAfterFollowingLinks {
    if metadata.is_file() {
        EntryKindAfterFollowingLinks::File
    } else if metadata.is_dir() {
        EntryKindAfterFollowingLinks::Directory
    } else {
        EntryKindAfterFollowingLinks::Other
    }
}

fn directory_entry_kind(file_type: fs::FileType) -> DirectoryEntryKind {
    if file_type.is_file() {
        DirectoryEntryKind::File
    } else if file_type.is_dir() {
        DirectoryEntryKind::Directory
    } else if file_type.is_symlink() {
        DirectoryEntryKind::SymbolicLink
    } else {
        DirectoryEntryKind::Other
    }
}

impl FileSystem for NativeFileSystem {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        match fs::metadata(path) {
            Ok(metadata) => Ok(Some(entry_kind_after_following_links(&metadata))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(input_output_error(path, &error)),
        }
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(path).map_err(|error| input_output_error(path, &error))? {
            let entry = entry.map_err(|error| input_output_error(path, &error))?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| FileSystemError::new(path, FileSystemFailure::EntryNameIsNotUtf8))?;
            let file_type = entry
                .file_type()
                .map_err(|error| input_output_error(&entry.path(), &error))?;
            entries.push(DirectoryEntry {
                name,
                kind: directory_entry_kind(file_type),
            });
        }
        entries.sort();
        Ok(entries)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        let bytes = fs::read(path).map_err(|error| input_output_error(path, &error))?;
        String::from_utf8(bytes)
            .map_err(|_| FileSystemError::new(path, FileSystemFailure::TextIsNotUtf8))
    }

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        std::env::current_dir().ok()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        fs::canonicalize(path).map_err(|error| input_output_error(path, &error))
    }
}
