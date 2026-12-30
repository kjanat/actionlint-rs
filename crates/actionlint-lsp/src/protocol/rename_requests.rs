use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckError;
use actionlint::editor_features::rename::RenameRefusal;
use actionlint::editor_features::rename::RenamedFile;
use actionlint::editor_features::rename::rename_at;
use actionlint::editor_features::rename::rename_target_at;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_semantic::Project;
use actionlint_semantic::cancellation::AnalysisCancellation;
use lsp_types::DocumentChanges;
use lsp_types::OneOf;
use lsp_types::OptionalVersionedTextDocumentIdentifier;
use lsp_types::PrepareRenameResponse;
use lsp_types::RenameParams;
use lsp_types::TextDocumentEdit;
use lsp_types::TextDocumentPositionParams;
use lsp_types::TextEdit;
use lsp_types::WorkspaceEdit;

use crate::protocol::editor_projects::EditorProjectReader;
use crate::protocol::editor_projects::ProjectReadRequest;
use crate::protocol::file_uri::PathConvention;
use crate::protocol::file_uri::file_uri_of_path;
use crate::protocol::file_uri::path_of_file_uri;
use crate::protocol::position_conversion::byte_offset_at;
use crate::protocol::position_conversion::lsp_range;
use crate::protocol::project_dependencies::ProjectDependencies;
use crate::protocol::project_dependencies::ProjectDependencyRecorder;
use crate::protocol::session::WorkspaceEditForm;
use crate::protocol::snapshot_analysis::OpenDocument;

pub(crate) enum RenameQuestion {
    Prepare(TextDocumentPositionParams),
    Rename(RenameParams),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct RenameSerial(pub(crate) u64);

impl RenameSerial {
    pub(crate) fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

pub struct RenameSnapshot {
    pub(crate) serial: RenameSerial,
    pub(crate) question: RenameQuestion,
    pub(crate) path_convention: PathConvention,
    pub(crate) workspace_roots: Vec<PathBuf>,
    pub(crate) workspace_edit_form: WorkspaceEditForm,
    pub(crate) open_documents: BTreeMap<PathBuf, OpenDocument>,
    pub(crate) cancellation: AnalysisCancellation,
}

pub(crate) enum RenameAnswer {
    Prepared(Option<PrepareRenameResponse>),
    Renamed(Option<WorkspaceEdit>),
}

pub struct AnsweredRename {
    pub(crate) serial: RenameSerial,
    pub(crate) dependencies: ProjectDependencies,
    pub(crate) outcome: Result<RenameAnswer, RenameRefusal>,
}

struct SnapshotProjects<'rename> {
    snapshot: &'rename RenameSnapshot,
    reader: &'rename dyn EditorProjectReader,
    dependencies: ProjectDependencyRecorder,
}

impl SnapshotProjects<'_> {
    fn read_holding(
        &self,
        file: &Path,
        renamed_files: &[RenamedFile<'_>],
    ) -> Result<Option<(Project, SourceId)>, CheckError> {
        let mut texts: BTreeMap<PathBuf, String> = self
            .snapshot
            .open_documents
            .iter()
            .map(|(path, document)| (path.clone(), document.text.clone()))
            .collect();
        let mut closed_file_originals = Vec::new();
        for renamed in renamed_files {
            let path = Path::new(renamed.name);
            if texts
                .insert(path.to_owned(), renamed.text.clone())
                .is_none()
            {
                closed_file_originals.push((path, renamed.original));
            }
        }
        let project = self.reader.read_project(&ProjectReadRequest {
            file,
            workspace_roots: &self.snapshot.workspace_roots,
            open_documents: &texts,
            closed_file_originals,
            dependencies: &self.dependencies,
            cancellation: &self.snapshot.cancellation,
        })?;
        Ok(project.and_then(|project| {
            let source = project
                .documents()
                .iter()
                .find(|document| Path::new(document.source().name()) == file)?
                .source()
                .id();
            Some((project, source))
        }))
    }
}

pub fn answer_rename(snapshot: RenameSnapshot, reader: &dyn EditorProjectReader) -> AnsweredRename {
    let projects = SnapshotProjects {
        snapshot: &snapshot,
        reader,
        dependencies: ProjectDependencyRecorder::default(),
    };
    let outcome = match &snapshot.question {
        RenameQuestion::Prepare(position) => {
            prepare_rename(&projects, position).map(RenameAnswer::Prepared)
        }
        RenameQuestion::Rename(parameters) => {
            rename(&projects, parameters).map(RenameAnswer::Renamed)
        }
    };
    AnsweredRename {
        serial: snapshot.serial,
        dependencies: projects.dependencies.into_dependencies(),
        outcome,
    }
}

fn open_document_at(
    projects: &SnapshotProjects<'_>,
    position: &TextDocumentPositionParams,
) -> Result<Option<(PathBuf, Project, SourceId, ByteOffset)>, RenameRefusal> {
    let snapshot = projects.snapshot;
    let Ok(path) = path_of_file_uri(&position.text_document.uri, snapshot.path_convention) else {
        return Ok(None);
    };
    if !snapshot.open_documents.contains_key(&path) {
        return Ok(None);
    }
    let Some((project, source)) = projects
        .read_holding(&path, &[])
        .map_err(|error| RenameRefusal::from(DiagnosticWording::stating(error.to_string())))?
    else {
        return Ok(None);
    };
    let Some(cursor) = project
        .source(source)
        .and_then(|text| byte_offset_at(text, position.position))
    else {
        return Ok(None);
    };
    Ok(Some((path, project, source, cursor)))
}

fn prepare_rename(
    projects: &SnapshotProjects<'_>,
    position: &TextDocumentPositionParams,
) -> Result<Option<PrepareRenameResponse>, RenameRefusal> {
    let Some((_, project, source, cursor)) = open_document_at(projects, position)? else {
        return Ok(None);
    };
    let target = rename_target_at(&project, source, cursor)?;
    Ok(target.and_then(|target| {
        Some(PrepareRenameResponse::RangeWithPlaceholder {
            range: lsp_range(
                project.source(target.location.source)?,
                target.location.span,
            )?,
            placeholder: target.name,
        })
    }))
}

fn rename(
    projects: &SnapshotProjects<'_>,
    parameters: &RenameParams,
) -> Result<Option<WorkspaceEdit>, RenameRefusal> {
    let snapshot = projects.snapshot;
    let Some((path, project, source, cursor)) =
        open_document_at(projects, &parameters.text_document_position)?
    else {
        return Ok(None);
    };
    let reread = |renamed_files: &[RenamedFile<'_>]| {
        projects
            .read_holding(&path, renamed_files)
            .map_err(|error| error.to_string())?
            .map(|(project, _)| project)
            .ok_or_else(|| format!("\"{}\" is missing after the rename", path.display()))
    };
    let Some(rename) = rename_at(&project, source, cursor, &parameters.new_name, &reread)? else {
        return Ok(None);
    };
    let mut file_edits: BTreeMap<PathBuf, Vec<TextEdit>> = BTreeMap::new();
    for edit in rename.fix.edits() {
        let Some(text) = project.source(edit.location.source) else {
            continue;
        };
        let Some(range) = lsp_range(text, edit.location.span) else {
            continue;
        };
        file_edits
            .entry(PathBuf::from(text.name()))
            .or_default()
            .push(TextEdit {
                range,
                new_text: edit.replacement.clone(),
            });
    }
    let mut changes = Vec::new();
    for (file, edits) in file_edits {
        let (uri, version) = match snapshot.open_documents.get(&file) {
            Some(document) => (document.uri.clone(), Some(document.version)),
            None => match file_uri_of_path(&file, snapshot.path_convention) {
                Some(uri) => (uri, None),
                None => continue,
            },
        };
        changes.push((uri, version, edits));
    }
    Ok(Some(match snapshot.workspace_edit_form {
        WorkspaceEditForm::UnversionedChanges => WorkspaceEdit {
            changes: Some(
                changes
                    .into_iter()
                    .map(|(uri, _, edits)| (uri, edits))
                    .collect(),
            ),
            ..WorkspaceEdit::default()
        },
        WorkspaceEditForm::VersionedDocumentChanges => WorkspaceEdit {
            document_changes: Some(DocumentChanges::Edits(
                changes
                    .into_iter()
                    .map(|(uri, version, edits)| TextDocumentEdit {
                        text_document: OptionalVersionedTextDocumentIdentifier { uri, version },
                        edits: edits.into_iter().map(OneOf::Left).collect(),
                    })
                    .collect(),
            )),
            ..WorkspaceEdit::default()
        },
    }))
}
