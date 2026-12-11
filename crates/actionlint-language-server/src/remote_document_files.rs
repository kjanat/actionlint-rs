use std::path::PathBuf;

pub trait RemoteDocumentFiles {
    fn file_of(&self, name: &str, text: &str) -> Option<PathBuf>;
}

pub struct WithoutRemoteDocumentFiles;

impl RemoteDocumentFiles for WithoutRemoteDocumentFiles {
    fn file_of(&self, _name: &str, _text: &str) -> Option<PathBuf> {
        None
    }
}
