use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::file_system::{
    DirectoryEntry, FileSystem, FileSystemEntryKind, FileSystemError, FileSystemFailure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NativeFileSystem;

fn input_output_error(path: &Path, error: &io::Error) -> FileSystemError {
    FileSystemError::new(path, FileSystemFailure::Io(error.kind()))
}

fn kind_of(file_type: fs::FileType) -> FileSystemEntryKind {
    if file_type.is_file() {
        FileSystemEntryKind::File
    } else if file_type.is_dir() {
        FileSystemEntryKind::Directory
    } else {
        FileSystemEntryKind::Other
    }
}

impl FileSystem for NativeFileSystem {
    fn entry_kind(&self, path: &Path) -> Result<Option<FileSystemEntryKind>, FileSystemError> {
        match fs::metadata(path) {
            Ok(metadata) => Ok(Some(kind_of(metadata.file_type()))),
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
                kind: kind_of(file_type),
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

    fn working_directory(&self) -> Option<PathBuf> {
        std::env::current_dir().ok()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        fs::canonicalize(path).map_err(|error| input_output_error(path, &error))
    }
}
