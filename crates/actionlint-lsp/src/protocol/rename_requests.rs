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
use crate::protocol::file_uri::PathConvention;
use crate::protocol::file_uri::file_uri_of_path;
use crate::protocol::file_uri::path_of_file_uri;
use crate::protocol::json_rpc_message::RequestId;
use crate::protocol::position_conversion::byte_offset_at;
use crate::protocol::position_conversion::lsp_range;
use crate::protocol::session::WorkspaceEditForm;
use crate::protocol::snapshot_analysis::OpenDocument;

pub(crate) enum RenameQuestion {
    Prepare(TextDocumentPositionParams),
    Rename(RenameParams),
}

pub struct RenameSnapshot {
    pub(crate) id: RequestId,
    pub(crate) question: RenameQuestion,
    pub(crate) path_convention: PathConvention,
    pub(crate) workspace_roots: Vec<PathBuf>,
    pub(crate) workspace_edit_form: WorkspaceEditForm,
    pub(crate) open_documents: BTreeMap<PathBuf, OpenDocument>,
}

pub(crate) enum RenameAnswer {
    Prepared(Option<PrepareRenameResponse>),
    Renamed(Option<WorkspaceEdit>),
}

pub struct AnsweredRename {
    pub(crate) id: RequestId,
    pub(crate) versions_read: BTreeMap<PathBuf, i32>,
    pub(crate) outcome: Result<RenameAnswer, RenameRefusal>,
}

pub fn answer_rename(snapshot: RenameSnapshot, reader: &dyn EditorProjectReader) -> AnsweredRename {
    let outcome = match &snapshot.question {
        RenameQuestion::Prepare(position) => {
            prepare_rename(&snapshot, reader, position).map(RenameAnswer::Prepared)
        }
        RenameQuestion::Rename(parameters) => {
            rename(&snapshot, reader, parameters).map(RenameAnswer::Renamed)
        }
    };
    AnsweredRename {
        id: snapshot.id,
        versions_read: snapshot
            .open_documents
            .iter()
            .map(|(path, document)| (path.clone(), document.version))
            .collect(),
        outcome,
    }
}

fn read_editor_project_holding(
    snapshot: &RenameSnapshot,
    reader: &dyn EditorProjectReader,
    path: &Path,
    renamed_files: &[RenamedFile],
) -> Result<Option<(Project, SourceId)>, CheckError> {
    let mut texts: BTreeMap<PathBuf, String> = snapshot
        .open_documents
        .iter()
        .map(|(path, document)| (path.clone(), document.text.clone()))
        .collect();
    for file in renamed_files {
        texts.insert(PathBuf::from(&file.name), file.text.clone());
    }
    let roots = snapshot
        .workspace_roots
        .iter()
        .filter(|root| path.starts_with(root));
    let documents_outside_every_root = snapshot.open_documents.keys().filter(|document| {
        snapshot
            .workspace_roots
            .iter()
            .all(|root| !document.starts_with(root))
    });
    let paths: Vec<PathBuf> = roots
        .cloned()
        .chain([path.to_path_buf()])
        .chain(documents_outside_every_root.cloned())
        .collect();
    let projects = reader.read_projects(&paths, &texts)?;
    Ok(projects.into_iter().find_map(|project| {
        let source = project
            .documents()
            .iter()
            .find(|document| Path::new(document.source().name()) == path)?
            .source()
            .id();
        Some((project, source))
    }))
}

fn open_document_at(
    snapshot: &RenameSnapshot,
    reader: &dyn EditorProjectReader,
    position: &TextDocumentPositionParams,
) -> Result<Option<(PathBuf, Project, SourceId, ByteOffset)>, RenameRefusal> {
    let Ok(path) = path_of_file_uri(&position.text_document.uri, snapshot.path_convention) else {
        return Ok(None);
    };
    if !snapshot.open_documents.contains_key(&path) {
        return Ok(None);
    }
    let Some((project, source)) = read_editor_project_holding(snapshot, reader, &path, &[])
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
    snapshot: &RenameSnapshot,
    reader: &dyn EditorProjectReader,
    position: &TextDocumentPositionParams,
) -> Result<Option<PrepareRenameResponse>, RenameRefusal> {
    let Some((_, project, source, cursor)) = open_document_at(snapshot, reader, position)? else {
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
    snapshot: &RenameSnapshot,
    reader: &dyn EditorProjectReader,
    parameters: &RenameParams,
) -> Result<Option<WorkspaceEdit>, RenameRefusal> {
    let Some((path, project, source, cursor)) =
        open_document_at(snapshot, reader, &parameters.text_document_position)?
    else {
        return Ok(None);
    };
    let reread = |renamed_files: &[RenamedFile]| {
        read_editor_project_holding(snapshot, reader, &path, renamed_files)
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
