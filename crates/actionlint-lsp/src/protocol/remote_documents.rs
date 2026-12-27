use std::path::Path;
use std::path::PathBuf;

pub trait RemoteDocumentFiles {
    fn file_of(&self, cache_directory: Option<&Path>, name: &str, text: &str) -> Option<PathBuf>;
}

pub struct WithoutRemoteDocumentFiles;

impl RemoteDocumentFiles for WithoutRemoteDocumentFiles {
    fn file_of(
        &self,
        _cache_directory: Option<&Path>,
        _name: &str,
        _text: &str,
    ) -> Option<PathBuf> {
        None
    }
}
