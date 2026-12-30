use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::host::FileSystem;
use actionlint::host::FileSystemError;
use actionlint::host::FileSystemFailure;
use actionlint::host::GitRepository;
use actionlint::loading::DiscoveryError;
use actionlint::loading::locate_project_root;
use actionlint::memory::EmptyWorkspaceFolders;
use actionlint::memory::NoGitRepository;
use actionlint::read_project_holding;
use actionlint_semantic::Project;
use actionlint_semantic::cancellation::AnalysisCancellation;

use crate::protocol::overlay::OpenDocumentGitOverlay;
use crate::protocol::overlay::OpenDocumentOverlay;
use crate::protocol::overlay::RenameScope;
use crate::protocol::project_dependencies::ProjectDependencyRecorder;

pub struct ProjectReadRequest<'request> {
    pub file: &'request Path,
    pub workspace_roots: &'request [PathBuf],
    pub open_documents: &'request BTreeMap<PathBuf, String>,
    pub closed_file_originals: Vec<(&'request Path, &'request str)>,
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
    let failure = |error: FileSystemError| CheckError::Discovery(DiscoveryError::FileSystem(error));
    let configuration_files = OpenDocumentOverlay {
        base: file_system,
        open_documents: request.open_documents,
        dependencies: Some(request.dependencies),
        rename_scope: None,
    };
    let folder = request
        .workspace_roots
        .iter()
        .filter(|root| request.file.starts_with(root))
        .max_by_key(|root| root.components().count());
    let Some(parent) = request.file.parent() else {
        return Ok(None);
    };
    let project = locate_project_root(file_system, parent, None)
        .map_err(failure)?
        .map(|located| located.root)
        .filter(|root| root.parent().is_some());
    let directory = match folder {
        Some(folder) => Some(
            project
                .as_ref()
                .filter(|root| root.starts_with(folder))
                .unwrap_or(folder),
        ),
        None if request.workspace_roots.is_empty() => project.as_ref(),
        None => None,
    };
    let root = directory.map_or(parent, |root| root.as_path());
    let git: &dyn GitRepository =
        if directory.is_none() || project.as_ref().is_some_and(|project| root != project) {
            &NoGitRepository
        } else {
            git
        };
    let resolved_root = configuration_files
        .resolve_symbolic_links(root)
        .map_err(failure)?;
    if let Some(folder) = folder
        && folder != root
        && !resolved_root.starts_with(
            configuration_files
                .resolve_symbolic_links(folder)
                .map_err(failure)?,
        )
    {
        return Err(failure(FileSystemError::new(
            root,
            FileSystemFailure::Io(io::ErrorKind::PermissionDenied),
        )));
    }
    let overlay = OpenDocumentOverlay {
        rename_scope: Some(RenameScope {
            root: root.to_owned(),
            resolved_root,
            denied: Default::default(),
        }),
        ..configuration_files
    };
    let other_paths: Vec<PathBuf> = match directory {
        Some(directory) => vec![directory.clone()],
        None => request
            .open_documents
            .keys()
            .filter(|path| path.starts_with(parent) && *path != request.file)
            .cloned()
            .collect(),
    };
    let result = read_project_holding(
        &overlay,
        &configuration_files,
        &OpenDocumentGitOverlay {
            base: git,
            open_documents: request.open_documents,
            dependencies: Some(request.dependencies),
        },
        request.file,
        &other_paths,
        settings,
        request.cancellation,
    );
    if let Some(error) = overlay
        .rename_scope
        .as_ref()
        .and_then(|scope| scope.denied.take())
    {
        return Err(failure(error));
    }
    for (path, original) in &request.closed_file_originals {
        overlay.check_rename_path(path).map_err(failure)?;
        if file_system.read_text_file(path).as_deref() != Ok(*original) {
            request.dependencies.record_change_on_disk(path);
            break;
        }
    }
    result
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
