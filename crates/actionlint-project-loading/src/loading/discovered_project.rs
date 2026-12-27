use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use actionlint_diagnostics::source_text::SourceId;
use actionlint_workflow_documents::model::DocumentKind;

use crate::host_ports::FileSystemError;
use crate::host_ports::location_name;
use actionlint_project_model::DocumentId;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectBuilderError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoveredDocument {
    pub id: DocumentId,
    pub kind: DocumentKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkippedRepositoryEntry {
    NeitherFileNorDirectory {
        repository_path: String,
    },
    UnreadableSymbolicLink {
        repository_path: String,
        error: FileSystemError,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiscoveredProject {
    root: PathBuf,
    builder: ProjectBuilder,
    documents: BTreeMap<String, DiscoveredDocument>,
    skipped_entries: Vec<SkippedRepositoryEntry>,
}

impl DiscoveredProject {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            builder: ProjectBuilder::new(),
            documents: BTreeMap::new(),
            skipped_entries: Vec::new(),
        }
    }

    pub fn skipped_entries(&self) -> &[SkippedRepositoryEntry] {
        &self.skipped_entries
    }

    pub(crate) fn record_skipped_entry(&mut self, entry: SkippedRepositoryEntry) {
        self.skipped_entries.push(entry);
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn file_location(&self, repository_path: &str) -> PathBuf {
        self.root.join(repository_path)
    }

    pub fn document_at(&self, repository_path: &str) -> Option<DiscoveredDocument> {
        self.documents.get(repository_path).copied()
    }

    pub fn documents(&self) -> impl Iterator<Item = (&str, DiscoveredDocument)> {
        self.documents
            .iter()
            .map(|(path, document)| (path.as_str(), *document))
    }

    pub(crate) fn builder(&self) -> &ProjectBuilder {
        &self.builder
    }

    pub fn builder_mut(&mut self) -> &mut ProjectBuilder {
        &mut self.builder
    }

    pub fn into_builder(self) -> ProjectBuilder {
        self.builder
    }

    pub(crate) fn add_document(
        &mut self,
        repository_path: &str,
        name: String,
        text: String,
        kind: DocumentKind,
        role: DocumentRole,
    ) -> Result<DocumentId, ProjectBuilderError> {
        let id = self.builder.add_document(name, text, kind, role)?;
        self.builder
            .record_document_repository_path(id, repository_path)?;
        self.documents
            .entry(repository_path.to_owned())
            .or_insert(DiscoveredDocument { id, kind });
        Ok(id)
    }

    pub(crate) fn add_referenced_document(
        &mut self,
        repository_path: &str,
        text: String,
        kind: DocumentKind,
        role: DocumentRole,
    ) -> Result<DocumentId, ProjectBuilderError> {
        let name = location_name(&self.root, repository_path);
        self.add_document(repository_path, name, text, kind, role)
    }

    pub(crate) fn add_referenced_source(
        &mut self,
        repository_path: &str,
        text: String,
    ) -> Result<SourceId, ProjectBuilderError> {
        let name = location_name(&self.root, repository_path);
        self.builder.add_source(name, text)
    }
}
