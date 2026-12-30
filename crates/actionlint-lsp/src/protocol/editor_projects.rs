use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::host::FileSystem;
use actionlint::host::GitRepository;
use actionlint::memory::EmptyWorkspaceFolders;
use actionlint::memory::NoGitRepository;
use actionlint::read_project_holding;
use actionlint_semantic::Project;
use actionlint_semantic::cancellation::AnalysisCancellation;

use crate::protocol::overlay::OpenDocumentGitOverlay;
use crate::protocol::overlay::OpenDocumentOverlay;
use crate::protocol::project_dependencies::ProjectDependencyRecorder;

pub struct ProjectReadRequest<'request> {
    pub file: &'request Path,
    pub workspace_roots: &'request [PathBuf],
    pub open_documents: &'request BTreeMap<PathBuf, String>,
    pub dependencies: &'request ProjectDependencyRecorder,
    pub cancellation: &'request AnalysisCancellation,
}

pub trait EditorProjectReader {
    fn read_project(&self, request: &ProjectReadRequest<'_>)
    -> Result<Option<Project>, CheckError>;
}

pub fn read_project_with_open_documents(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    settings: &CheckSettings,
    request: &ProjectReadRequest<'_>,
) -> Result<Option<Project>, CheckError> {
    let documents_outside_every_root = request.open_documents.keys().filter(|document| {
        request
            .workspace_roots
            .iter()
            .all(|root| !document.starts_with(root))
    });
    let other_paths: Vec<PathBuf> = request
        .workspace_roots
        .iter()
        .chain(documents_outside_every_root)
        .cloned()
        .collect();
    read_project_holding(
        &OpenDocumentOverlay {
            base: file_system,
            open_documents: request.open_documents,
            dependencies: Some(request.dependencies),
        },
        &OpenDocumentGitOverlay {
            base: git,
            open_documents: request.open_documents,
            dependencies: Some(request.dependencies),
        },
        request.file,
        &other_paths,
        settings,
        request.cancellation,
    )
}

pub struct OpenDocumentsAlone;

impl EditorProjectReader for OpenDocumentsAlone {
    fn read_project(
        &self,
        request: &ProjectReadRequest<'_>,
    ) -> Result<Option<Project>, CheckError> {
        read_project_with_open_documents(
            &EmptyWorkspaceFolders::new(request.workspace_roots),
            &NoGitRepository,
            &CheckSettings::default(),
            request,
        )
    }
}
