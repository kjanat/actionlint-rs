use std::collections::BTreeMap;
use std::path::PathBuf;

use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::host::FileSystem;
use actionlint::host::GitRepository;
use actionlint::memory::EmptyWorkspaceFolders;
use actionlint::memory::NoGitRepository;
use actionlint::read_projects;
use actionlint_semantic::Project;
use actionlint_semantic::cancellation::AnalysisCancellation;

use crate::protocol::overlay::OpenDocumentGitOverlay;
use crate::protocol::overlay::OpenDocumentOverlay;

pub trait EditorProjectReader {
    fn read_projects(
        &self,
        paths: &[PathBuf],
        open_documents: &BTreeMap<PathBuf, String>,
    ) -> Result<Vec<Project>, CheckError>;
}

pub fn read_projects_with_open_documents(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    settings: &CheckSettings,
    paths: &[PathBuf],
    open_documents: &BTreeMap<PathBuf, String>,
) -> Result<Vec<Project>, CheckError> {
    read_projects(
        &OpenDocumentOverlay {
            base: file_system,
            open_documents,
        },
        &OpenDocumentGitOverlay {
            base: git,
            open_documents,
        },
        paths,
        settings,
        &AnalysisCancellation::never_cancelled(),
    )
}

pub struct OpenDocumentsAlone;

impl EditorProjectReader for OpenDocumentsAlone {
    fn read_projects(
        &self,
        paths: &[PathBuf],
        open_documents: &BTreeMap<PathBuf, String>,
    ) -> Result<Vec<Project>, CheckError> {
        read_projects_with_open_documents(
            &EmptyWorkspaceFolders::new(paths),
            &NoGitRepository,
            &CheckSettings::default(),
            paths,
            open_documents,
        )
    }
}
