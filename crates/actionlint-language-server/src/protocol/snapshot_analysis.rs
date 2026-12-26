use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckEnvironment;
use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::check_paths_with_configuration_until_cancelled;
use actionlint_project_model::cancellation::AnalysisCancellation;
use lsp_types::Uri;

use crate::protocol::analysis_notes::AnalysisNote;
use crate::protocol::analysis_notes::analysis_notes;
use crate::protocol::file_uri::PathConvention;
use crate::protocol::file_uri::file_uri_of_path;
use crate::protocol::open_document_overlay::OpenDocumentGitOverlay;
use crate::protocol::open_document_overlay::OpenDocumentOverlay;
use crate::protocol::published_diagnostics::PublishedAnalysis;
use crate::protocol::published_diagnostics::published_analysis;
use crate::protocol::remote_document_files::RemoteDocumentFiles;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct AnalysisGeneration(pub(crate) u64);

impl AnalysisGeneration {
    pub(crate) fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct OpenDocument {
    pub(crate) uri: Uri,
    pub(crate) version: i32,
    pub(crate) text: String,
}

pub struct AnalysisSnapshot {
    pub(crate) generation: AnalysisGeneration,
    pub(crate) path_convention: PathConvention,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) open_documents: BTreeMap<PathBuf, OpenDocument>,
    pub(crate) cancellation: AnalysisCancellation,
}

pub struct CompletedAnalysis {
    pub(crate) generation: AnalysisGeneration,
    pub(crate) outcome: Result<PublishedAnalysis, CheckError>,
}

fn uri_of(snapshot: &AnalysisSnapshot, path: &Path) -> Option<Uri> {
    match snapshot.open_documents.get(path) {
        Some(document) => Some(document.uri.clone()),
        None => file_uri_of_path(path, snapshot.path_convention),
    }
}

pub fn analyze_snapshot(
    environment: &CheckEnvironment<'_>,
    settings: &CheckSettings,
    snapshot: &AnalysisSnapshot,
    notes_of_the_host: &[AnalysisNote],
    remote_document_files: &dyn RemoteDocumentFiles,
) -> CompletedAnalysis {
    let outcome = if snapshot.paths.is_empty() {
        Ok(PublishedAnalysis::default())
    } else {
        let open_texts: BTreeMap<PathBuf, String> = snapshot
            .open_documents
            .iter()
            .map(|(path, document)| (path.clone(), document.text.clone()))
            .collect();
        let file_system = OpenDocumentOverlay {
            base: environment.file_system,
            open_documents: &open_texts,
        };
        let git = OpenDocumentGitOverlay {
            base: environment.git,
            open_documents: &open_texts,
        };
        let environment = CheckEnvironment {
            file_system: &file_system,
            git: &git,
            platform_cache_directory: environment.platform_cache_directory.clone(),
            remote_files: environment.remote_files,
            external_rule_provider_loader: environment.external_rule_provider_loader,
            repository_file_scope: environment.repository_file_scope,
        };
        check_paths_with_configuration_until_cancelled(
            &environment,
            &snapshot.paths,
            settings,
            &snapshot.cancellation,
        )
        .map(|projects| {
            let uri_of = |path: &Path| uri_of(snapshot, path);
            PublishedAnalysis {
                notes: analysis_notes(&projects, notes_of_the_host, &uri_of),
                ..published_analysis(
                    &projects,
                    &uri_of,
                    remote_document_files,
                    snapshot.path_convention,
                )
            }
        })
    };
    CompletedAnalysis {
        generation: snapshot.generation,
        outcome,
    }
}
