use std::path::Path;
use std::path::PathBuf;

use super::adapter_errors::AdapterError;

pub(crate) fn require_checkout(checkout: &Path) -> Result<(), AdapterError> {
    if checkout.is_dir() {
        Ok(())
    } else {
        Err(AdapterError::MissingCheckout {
            path: checkout.to_path_buf(),
        })
    }
}

pub(crate) fn read_fixture_text(path: &Path) -> Result<String, AdapterError> {
    std::fs::read_to_string(path).map_err(|error| AdapterError::UnreadablePath {
        path: path.to_path_buf(),
        error_kind: error.kind(),
    })
}

pub(crate) fn sorted_files_in_directory(
    directory: &Path,
    accepts_file_name: impl Fn(&str) -> bool,
) -> Result<Vec<PathBuf>, AdapterError> {
    let unreadable = |error: std::io::Error| AdapterError::UnreadablePath {
        path: directory.to_path_buf(),
        error_kind: error.kind(),
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).map_err(unreadable)? {
        let path = entry.map_err(unreadable)?.path();
        let accepted = path.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(&accepts_file_name);
        if accepted {
            files.push(path);
        }
    }
    files.sort();
    if files.is_empty() {
        return Err(AdapterError::NoFixtureFiles {
            directory: directory.to_path_buf(),
        });
    }
    Ok(files)
}

pub(crate) fn relative_slash_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
