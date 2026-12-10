use actionlint_source_text::SourceId;
use actionlint_workflow_model::{ActionManifest, RepositoryReference};

use crate::documents::DocumentId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionId(usize);

impl ActionId {
    pub(crate) fn new(index: usize) -> Self {
        Self(index)
    }

    pub(crate) fn index(self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub identity: ActionIdentity,
    pub declaration: ActionDeclaration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionIdentity {
    Repository(RepositoryReference),
    DirectoryInProject { path: String },
    ContainerImage { image: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionDeclaration {
    ManifestFile { manifest: DocumentId },
    DockerfileWithoutManifest { dockerfile: SourceId },
    ContainerImageInUses { image: String },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActionInterface<'project> {
    Declared { manifest: &'project ActionManifest },
    Undeclared,
    ManifestUnavailable,
}
