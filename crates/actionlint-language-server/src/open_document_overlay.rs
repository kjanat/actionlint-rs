use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use actionlint_host_interfaces::{
    DirectoryEntry, FileSystem, FileSystemEntryKind, FileSystemError,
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
                    FileSystemEntryKind::Directory
                } else {
                    FileSystemEntryKind::File
                };
                Some(DirectoryEntry { name, kind })
            })
            .collect()
    }
}

impl FileSystem for OpenDocumentOverlay<'_> {
    fn entry_kind(&self, path: &Path) -> Result<Option<FileSystemEntryKind>, FileSystemError> {
        if self.open_documents.contains_key(path) {
            return Ok(Some(FileSystemEntryKind::File));
        }
        match self.base.entry_kind(path)? {
            Some(kind) => Ok(Some(kind)),
            None => {
                Ok((!self.open_children_of(path).is_empty())
                    .then_some(FileSystemEntryKind::Directory))
            }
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_host_interfaces::InMemoryFileSystem;

    fn entry(name: &str, kind: FileSystemEntryKind) -> DirectoryEntry {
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
                entry("a.yml", FileSystemEntryKind::File),
                entry("b.yml", FileSystemEntryKind::File),
                entry("new", FileSystemEntryKind::Directory),
            ])
        );
        assert_eq!(
            overlay.read_directory(Path::new("/repository/new")),
            Ok(vec![entry("action.yml", FileSystemEntryKind::File)])
        );
        let kind = |path: &str| overlay.entry_kind(Path::new(path));
        assert_eq!(
            kind("/repository/a.yml"),
            Ok(Some(FileSystemEntryKind::File))
        );
        assert_eq!(
            kind("/repository/new"),
            Ok(Some(FileSystemEntryKind::Directory))
        );
        assert_eq!(
            kind("/repository"),
            Ok(Some(FileSystemEntryKind::Directory))
        );
        assert_eq!(kind("/elsewhere"), Ok(None));
        assert!(
            overlay
                .read_directory(Path::new("/elsewhere"))
                .unwrap_err()
                .is_not_found()
        );
    }
}
