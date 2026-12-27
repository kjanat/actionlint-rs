use indoc::formatdoc;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckError;
use actionlint_diagnostics::ReportedText;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_semantic::Project;
use actionlint_semantic::cancellation::AnalysisCancellationRequester;
use lsp_types::CodeAction;
use lsp_types::CodeActionKind;
use lsp_types::CodeActionOptions;
use lsp_types::CodeActionOrCommand;
use lsp_types::CodeActionParams;
use lsp_types::CodeActionProviderCapability;
use lsp_types::DiagnosticTag;
use lsp_types::DidChangeTextDocumentParams;
use lsp_types::DidChangeWatchedFilesParams;
use lsp_types::DidChangeWatchedFilesRegistrationOptions;
use lsp_types::DidCloseTextDocumentParams;
use lsp_types::DidOpenTextDocumentParams;
use lsp_types::DidSaveTextDocumentParams;
use lsp_types::DocumentChanges;
use lsp_types::DocumentHighlight;
use lsp_types::DocumentHighlightKind;
use lsp_types::DocumentHighlightParams;
use lsp_types::FileSystemWatcher;
use lsp_types::GlobPattern;
use lsp_types::GotoDefinitionParams;
use lsp_types::GotoDefinitionResponse;
use lsp_types::Hover;
use lsp_types::HoverContents;
use lsp_types::HoverParams;
use lsp_types::HoverProviderCapability;
use lsp_types::InitializeParams;
use lsp_types::InitializeResult;
use lsp_types::Location;
use lsp_types::LogMessageParams;
use lsp_types::MarkupContent;
use lsp_types::MarkupKind;
use lsp_types::MessageType;
use lsp_types::OneOf;
use lsp_types::OptionalVersionedTextDocumentIdentifier;
use lsp_types::Position;
use lsp_types::PositionEncodingKind;
use lsp_types::PrepareRenameResponse;
use lsp_types::PublishDiagnosticsParams;
use lsp_types::Range;
use lsp_types::ReferenceParams;
use lsp_types::Registration;
use lsp_types::RegistrationParams;
use lsp_types::RelativePattern;
use lsp_types::RenameOptions;
use lsp_types::RenameParams;
use lsp_types::ServerCapabilities;
use lsp_types::ServerInfo;
use lsp_types::ShowMessageParams;
use lsp_types::TextDocumentContentChangeEvent;
use lsp_types::TextDocumentEdit;
use lsp_types::TextDocumentPositionParams;
use lsp_types::TextDocumentSyncCapability;
use lsp_types::TextDocumentSyncKind;
use lsp_types::TextDocumentSyncOptions;
use lsp_types::TextDocumentSyncSaveOptions;
use lsp_types::TextEdit;
use lsp_types::Uri;
use lsp_types::WorkDoneProgressOptions;
use lsp_types::WorkspaceEdit;
use lsp_types::notification::DidChangeTextDocument;
use lsp_types::notification::DidChangeWatchedFiles;
use lsp_types::notification::DidCloseTextDocument;
use lsp_types::notification::DidOpenTextDocument;
use lsp_types::notification::DidSaveTextDocument;
use lsp_types::notification::Exit;
use lsp_types::notification::LogMessage;
use lsp_types::notification::Notification as _;
use lsp_types::notification::PublishDiagnostics;
use lsp_types::notification::ShowMessage;
use lsp_types::request::CodeActionRequest;
use lsp_types::request::DocumentHighlightRequest;
use lsp_types::request::GotoDefinition;
use lsp_types::request::HoverRequest;
use lsp_types::request::Initialize;
use lsp_types::request::PrepareRenameRequest;
use lsp_types::request::References;
use lsp_types::request::RegisterCapability;
use lsp_types::request::Rename;
use lsp_types::request::Request as _;
use lsp_types::request::Shutdown;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::protocol::analysis_notes::AnalysisNote;
use crate::protocol::editor_projects::EditorProjectReader;
use crate::protocol::editor_projects::OpenDocumentsAlone;
use crate::protocol::file_uri::FileUriProblem;
use crate::protocol::file_uri::PathConvention;
use crate::protocol::file_uri::file_uri_of_path;
use crate::protocol::file_uri::path_of_file_uri;
use crate::protocol::finding_hover::finding_hover_blocks;
use crate::protocol::json_rpc_message::JsonRpcErrorCode;
use crate::protocol::json_rpc_message::JsonRpcMessage;
use crate::protocol::json_rpc_message::JsonRpcNotification;
use crate::protocol::json_rpc_message::JsonRpcRequest;
use crate::protocol::json_rpc_message::JsonRpcResponse;
use crate::protocol::json_rpc_message::RequestId;
use crate::protocol::json_rpc_message::ResponseError;
use crate::protocol::json_rpc_message::ResponseOutcome;
use crate::protocol::position_conversion::byte_offset_at;
use crate::protocol::position_conversion::byte_span_of;
use crate::protocol::position_conversion::lsp_range;
use crate::protocol::published::FileEdits;
use crate::protocol::published::FixPreference;
use crate::protocol::published::NEEDS_REVIEW_FIX_KIND;
use crate::protocol::published::PlacedText;
use crate::protocol::published::PublishedAnalysis;
use crate::protocol::published::PublishedDiagnostic;
use crate::protocol::published::PublishedFile;
use crate::protocol::published::PublishedFix;
use crate::protocol::published::PublishedValidity;
use crate::protocol::published::TrackedTextEdit;
use crate::protocol::published::UnplacedDiagnostic;
use crate::protocol::published::UnplacedLocationReason;
use crate::protocol::snapshot_analysis::AnalysisGeneration;
use crate::protocol::snapshot_analysis::AnalysisSnapshot;
use crate::protocol::snapshot_analysis::CompletedAnalysis;
use crate::protocol::snapshot_analysis::OpenDocument;
use actionlint::editor_features::callee_hover::hover_target_blocks;
use actionlint::editor_features::hover_content::HoverBlock;
use actionlint::editor_features::hover_content::HoverTextFormat;
use actionlint::editor_features::hover_content::rendered_hover;
use actionlint::editor_features::rename::RenameRefusal;
use actionlint::editor_features::rename::RenamedFile;
use actionlint::editor_features::rename::rename_at;
use actionlint::editor_features::rename::rename_target_at;
use actionlint_diagnostics::DiagnosticWording;

const SERVER_NAME: &str = "actionlint";
const WATCHED_FILES_REGISTRATION_ID: &str = "actionlint-watched-files";

pub const ANALYSIS_NOTES_METHOD: &str = "actionlint/analysisNotes";
pub const FIX_ALL_KIND: &str = "source.fixAll.actionlint";
pub const FIX_ALL_TITLE: &str = "Fix all safe problems in this file";

/// The configuration file candidates follow the Go configuration documentation.
///
/// - [`docs/config.md`, lines 22 to 24][configuration-file-candidates]
///
/// [configuration-file-candidates]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L22-L24
const WATCHED_FILE_GLOBS: [&str; 4] = [
    "**/.github/actionlint.{yaml,yml,json,jsonc,toml}",
    "**/.github/workflows/*.{yml,yaml}",
    "**/action.{yml,yaml}",
    "**/{Dockerfile,dockerfile}",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerExit {
    ExitAfterShutdownRequest,
    ExitWithoutShutdownRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientMessageOutcome {
    KeepServing,
    Exit(ServerExit),
}

#[derive(Debug)]
pub enum LanguageServerSessionError {
    InvalidInitializeParameters(serde_json::Error),
    MessageSerialization(serde_json::Error),
}

impl fmt::Display for LanguageServerSessionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInitializeParameters(error) => {
                write!(formatter, "the initialize parameters are invalid: {error}")
            }
            Self::MessageSerialization(error) => {
                write!(formatter, "a message could not be serialized: {error}")
            }
        }
    }
}

impl Error for LanguageServerSessionError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerPhase {
    AwaitingInitialize,
    Running,
    ShutdownRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkspaceEditForm {
    VersionedDocumentChanges,
    UnversionedChanges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisNotesDelivery {
    ClientReadsAnalysisNotes,
    ClientIgnoresAnalysisNotes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiagnosticDataDelivery {
    ClientKeepsDiagnosticData,
    ClientDropsDiagnosticData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RelatedInformationDelivery {
    ClientShowsRelatedInformation,
    ClientIgnoresRelatedInformation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeActionLiteralSupport {
    ClientAcceptsCodeActionLiterals,
    ClientAcceptsCommandsOnly,
}

#[derive(Serialize)]
struct FindingData<'finding> {
    rule: &'finding str,
    statement: &'finding str,
    help: Option<&'finding str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchedFilePatternForm {
    ClientMatchesRelativePatterns,
    ClientMatchesTextPatternsOnly,
}

#[derive(Debug, Clone, PartialEq)]
struct FilePublication {
    version: Option<i32>,
    diagnostics: Vec<lsp_types::Diagnostic>,
}

#[derive(Serialize)]
struct AnalysisNotesParams<'notes> {
    notes: &'notes [AnalysisNote],
}

const MOST_ANALYSES_RUNNING_AT_ONCE: usize = 4;

type HelpForCheckError = fn(&CheckError) -> Option<&'static str>;

pub struct LanguageServerSession {
    path_convention: PathConvention,
    workspace_roots: Vec<PathBuf>,
    workspace_edit_form: WorkspaceEditForm,
    analysis_notes_delivery: AnalysisNotesDelivery,
    diagnostic_data_delivery: DiagnosticDataDelivery,
    related_information_delivery: RelatedInformationDelivery,
    diagnostic_tags_the_client_shows: Vec<DiagnosticTag>,
    hover_text_format: HoverTextFormat,
    code_action_literal_support: CodeActionLiteralSupport,
    open_documents: BTreeMap<PathBuf, OpenDocument>,
    scheduled_generation: AnalysisGeneration,
    scheduled_analysis_cancellation: AnalysisCancellationRequester,
    published: PublishedAnalysis,
    configuration_file: Option<PathBuf>,
    help_for_check_error: HelpForCheckError,
    phase: ServerPhase,
    shown_check_failure: Option<String>,
    last_publication_of_each_file: Vec<(Uri, FilePublication)>,
    last_sent_analysis_notes: Option<Vec<AnalysisNote>>,
    shown_notes: BTreeSet<String>,
    outgoing_messages: Vec<JsonRpcMessage>,
    analyses_to_start: Vec<AnalysisSnapshot>,
    running_analyses: usize,
    project_reader: Box<dyn EditorProjectReader>,
}

fn server_capabilities() -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(PositionEncodingKind::UTF16),
        text_document_sync: Some(TextDocumentSyncCapability::Options(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::INCREMENTAL),
                save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                ..TextDocumentSyncOptions::default()
            },
        )),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        definition_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![
                CodeActionKind::QUICKFIX,
                CodeActionKind::new(NEEDS_REVIEW_FIX_KIND),
                CodeActionKind::new(FIX_ALL_KIND),
                CodeActionKind::REFACTOR_REWRITE,
            ]),
            ..CodeActionOptions::default()
        })),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: WorkDoneProgressOptions::default(),
        })),
        ..ServerCapabilities::default()
    }
}

fn workspace_roots(parameters: &InitializeParams, path_convention: PathConvention) -> Vec<PathBuf> {
    parameters
        .workspace_folders
        .iter()
        .flatten()
        .filter_map(|folder| path_of_file_uri(&folder.uri, path_convention).ok())
        .collect()
}

fn client_registers_watched_files_dynamically(parameters: &InitializeParams) -> bool {
    parameters
        .capabilities
        .workspace
        .as_ref()
        .and_then(|workspace| workspace.did_change_watched_files)
        .and_then(|watched| watched.dynamic_registration)
        == Some(true)
}

fn watched_file_pattern_form(parameters: &InitializeParams) -> WatchedFilePatternForm {
    let relative_pattern_support = parameters
        .capabilities
        .workspace
        .as_ref()
        .and_then(|workspace| workspace.did_change_watched_files)
        .and_then(|watched| watched.relative_pattern_support);
    if relative_pattern_support == Some(true) {
        WatchedFilePatternForm::ClientMatchesRelativePatterns
    } else {
        WatchedFilePatternForm::ClientMatchesTextPatternsOnly
    }
}

fn watcher_of_one_file(path: &Path, path_convention: PathConvention) -> Option<FileSystemWatcher> {
    let directory = file_uri_of_path(path.parent()?, path_convention)?;
    let file_name = path.file_name()?.to_str()?.to_owned();
    Some(FileSystemWatcher {
        glob_pattern: GlobPattern::Relative(RelativePattern {
            base_uri: OneOf::Right(directory),
            pattern: file_name,
        }),
        kind: None,
    })
}

fn workspace_edit_form(parameters: &InitializeParams) -> WorkspaceEditForm {
    let document_changes = parameters
        .capabilities
        .workspace
        .as_ref()
        .and_then(|workspace| workspace.workspace_edit.as_ref())
        .and_then(|workspace_edit| workspace_edit.document_changes);
    if document_changes == Some(true) {
        WorkspaceEditForm::VersionedDocumentChanges
    } else {
        WorkspaceEditForm::UnversionedChanges
    }
}

fn analysis_notes_delivery(parameters: &InitializeParams) -> AnalysisNotesDelivery {
    let declared = parameters
        .capabilities
        .experimental
        .as_ref()
        .and_then(|experimental| experimental.get(ANALYSIS_NOTES_METHOD))
        .and_then(serde_json::Value::as_bool);
    if declared == Some(true) {
        AnalysisNotesDelivery::ClientReadsAnalysisNotes
    } else {
        AnalysisNotesDelivery::ClientIgnoresAnalysisNotes
    }
}

fn diagnostic_data_delivery(parameters: &InitializeParams) -> DiagnosticDataDelivery {
    let data_support = parameters
        .capabilities
        .text_document
        .as_ref()
        .and_then(|text_document| text_document.publish_diagnostics.as_ref())
        .and_then(|publish_diagnostics| publish_diagnostics.data_support);
    if data_support == Some(true) {
        DiagnosticDataDelivery::ClientKeepsDiagnosticData
    } else {
        DiagnosticDataDelivery::ClientDropsDiagnosticData
    }
}

fn related_information_delivery(parameters: &InitializeParams) -> RelatedInformationDelivery {
    let related_information = parameters
        .capabilities
        .text_document
        .as_ref()
        .and_then(|text_document| text_document.publish_diagnostics.as_ref())
        .and_then(|publish_diagnostics| publish_diagnostics.related_information);
    if related_information == Some(true) {
        RelatedInformationDelivery::ClientShowsRelatedInformation
    } else {
        RelatedInformationDelivery::ClientIgnoresRelatedInformation
    }
}

fn diagnostic_tags_the_client_shows(parameters: &InitializeParams) -> Vec<DiagnosticTag> {
    parameters
        .capabilities
        .text_document
        .as_ref()
        .and_then(|text_document| text_document.publish_diagnostics.as_ref())
        .and_then(|publish_diagnostics| publish_diagnostics.tag_support.as_ref())
        .map(|tag_support| tag_support.value_set.clone())
        .unwrap_or_default()
}

fn hover_text_format(parameters: &InitializeParams) -> HoverTextFormat {
    let reads_markdown = parameters
        .capabilities
        .text_document
        .as_ref()
        .and_then(|text_document| text_document.hover.as_ref())
        .and_then(|hover| hover.content_format.as_ref())
        .is_some_and(|formats| formats.contains(&MarkupKind::Markdown));
    if reads_markdown {
        HoverTextFormat::Markdown
    } else {
        HoverTextFormat::PlainText
    }
}

fn code_action_literal_support(parameters: &InitializeParams) -> CodeActionLiteralSupport {
    let literal_support = parameters
        .capabilities
        .text_document
        .as_ref()
        .and_then(|text_document| text_document.code_action.as_ref())
        .and_then(|code_action| code_action.code_action_literal_support.as_ref());
    match literal_support {
        Some(_) => CodeActionLiteralSupport::ClientAcceptsCodeActionLiterals,
        None => CodeActionLiteralSupport::ClientAcceptsCommandsOnly,
    }
}

fn editor_tag(reported_text: ReportedText) -> DiagnosticTag {
    match reported_text {
        ReportedText::WithoutEffect => DiagnosticTag::UNNECESSARY,
        ReportedText::Deprecated => DiagnosticTag::DEPRECATED,
    }
}

fn kind_is_requested(kind: &CodeActionKind, only: Option<&[CodeActionKind]>) -> bool {
    only.is_none_or(|requested| {
        requested.iter().any(|requested| {
            kind.as_str() == requested.as_str()
                || kind
                    .as_str()
                    .strip_prefix(requested.as_str())
                    .is_some_and(|rest| rest.starts_with('.'))
        })
    })
}

fn edits_conflict(left: Range, right: Range) -> bool {
    let key = |position: Position| (position.line, position.character);
    let overlap = key(left.start) < key(right.end) && key(right.start) < key(left.end);
    let an_insertion_touches =
        (left.start == left.end || right.start == right.end) && ranges_touch(left, right);
    overlap || an_insertion_touches
}

fn text_edits_of(file: &FileEdits) -> Vec<TextEdit> {
    file.edits
        .iter()
        .map(|tracked| tracked.edit.clone())
        .collect()
}

fn parameters_of<P: DeserializeOwned>(value: serde_json::Value) -> Result<P, serde_json::Error> {
    serde_json::from_value(value)
}

fn position_is_within(position: Position, range: Range) -> bool {
    let key = |position: Position| (position.line, position.character);
    key(range.start) <= key(position) && key(position) <= key(range.end)
}

fn ranges_touch(left: Range, right: Range) -> bool {
    let key = |position: Position| (position.line, position.character);
    key(left.start) <= key(right.end) && key(right.start) <= key(left.end)
}

fn fix_all_of(file: &PublishedFile) -> Option<PublishedFix> {
    let mut chosen: Vec<TrackedTextEdit> = Vec::new();
    let safe_fixes_of_this_file = file
        .diagnostics
        .iter()
        .filter(|published| published.validity == PublishedValidity::MatchesTheCurrentText)
        .flat_map(|published| &published.fixes)
        .filter(|fix| {
            fix.validity == PublishedValidity::MatchesTheCurrentText
                && fix.preferred == FixPreference::PreferredSafeFix
                && fix.edits.iter().all(|edits| edits.path == file.path)
        });
    for fix in safe_fixes_of_this_file {
        let edits: Vec<&TrackedTextEdit> =
            fix.edits.iter().flat_map(|edits| &edits.edits).collect();
        if edits.iter().all(|edit| chosen.contains(edit)) {
            continue;
        }
        let conflicts = edits.iter().any(|edit| {
            chosen
                .iter()
                .any(|earlier| edits_conflict(earlier.edit.range, edit.edit.range))
        });
        if !conflicts {
            chosen.extend(edits.into_iter().cloned());
        }
    }
    if chosen.is_empty() {
        return None;
    }
    chosen.sort_by_key(|tracked| {
        (
            tracked.edit.range.start.line,
            tracked.edit.range.start.character,
        )
    });
    Some(PublishedFix {
        title: FIX_ALL_TITLE.to_owned(),
        kind: CodeActionKind::new(FIX_ALL_KIND),
        preferred: FixPreference::PreferredSafeFix,
        edits: vec![FileEdits {
            path: file.path.clone(),
            uri: file.uri.clone(),
            edits: chosen,
        }],
        validity: PublishedValidity::MatchesTheCurrentText,
    })
}

fn unplaced_log_message(unplaced: &UnplacedDiagnostic) -> String {
    let reason = match &unplaced.reason {
        UnplacedLocationReason::SourceIsMissing => {
            "its source is missing from the project".to_owned()
        }
        UnplacedLocationReason::PathHasNoFileUri(path) => {
            format!("{} has no file URI", path.display())
        }
        UnplacedLocationReason::SpanIsNotOnCharacterBoundaries => {
            "its span does not start and end on character boundaries".to_owned()
        }
    };
    format!(
        "a {} finding has no place in the editor because {reason}: {}",
        unplaced.rule, unplaced.message
    )
}

fn check_failure_message(error: &CheckError, help: Option<&str>) -> String {
    match help {
        Some(help) => formatdoc! {r#"
            the check failed: {error}

            help: {help}"#},
        None => format!("the check failed: {error}"),
    }
}

fn uri_problem(problem: &FileUriProblem) -> &'static str {
    match problem {
        FileUriProblem::NotAFileUri => "it is not a file URI",
        FileUriProblem::NamesAnotherHost => "it names a host other than this machine",
        FileUriProblem::InvalidPercentEncoding => "it holds an invalid percent encoding",
        FileUriProblem::PathIsNotUtf8 => "its path is not UTF-8",
        FileUriProblem::PathIsNotAbsolute => "its path is not absolute",
    }
}

enum ContentChangeFailure {
    RangeOutsideTheDocument(Range),
}

fn applied_change(
    text: &str,
    change: &TextDocumentContentChangeEvent,
) -> Result<String, ContentChangeFailure> {
    let Some(range) = change.range else {
        return Ok(change.text.clone());
    };
    let failure = || ContentChangeFailure::RangeOutsideTheDocument(range);
    let source = SourceText::new(SourceId::new(0), "", text).map_err(|_| failure())?;
    let span = byte_span_of(&source, range).ok_or_else(failure)?;
    let mut changed = text.to_owned();
    changed.replace_range(span.start().to_usize()..span.end().to_usize(), &change.text);
    Ok(changed)
}

impl LanguageServerSession {
    pub fn new(configuration_file: Option<PathBuf>, path_convention: PathConvention) -> Self {
        Self {
            path_convention,
            workspace_roots: Vec::new(),
            workspace_edit_form: WorkspaceEditForm::UnversionedChanges,
            analysis_notes_delivery: AnalysisNotesDelivery::ClientIgnoresAnalysisNotes,
            diagnostic_data_delivery: DiagnosticDataDelivery::ClientDropsDiagnosticData,
            related_information_delivery:
                RelatedInformationDelivery::ClientIgnoresRelatedInformation,
            diagnostic_tags_the_client_shows: Vec::new(),
            hover_text_format: HoverTextFormat::PlainText,
            code_action_literal_support: CodeActionLiteralSupport::ClientAcceptsCommandsOnly,
            open_documents: BTreeMap::new(),
            scheduled_generation: AnalysisGeneration::default(),
            scheduled_analysis_cancellation: AnalysisCancellationRequester::new(),
            published: PublishedAnalysis::default(),
            configuration_file,
            help_for_check_error: |_| None,
            phase: ServerPhase::AwaitingInitialize,
            shown_check_failure: None,
            last_publication_of_each_file: Vec::new(),
            last_sent_analysis_notes: None,
            shown_notes: BTreeSet::new(),
            outgoing_messages: Vec::new(),
            analyses_to_start: Vec::new(),
            running_analyses: 0,
            project_reader: Box::new(OpenDocumentsAlone),
        }
    }

    pub fn with_project_reader(self, project_reader: Box<dyn EditorProjectReader>) -> Self {
        Self {
            project_reader,
            ..self
        }
    }

    pub fn with_help_for_check_errors(self, help_for_check_error: HelpForCheckError) -> Self {
        Self {
            help_for_check_error,
            ..self
        }
    }

    pub fn initialize(
        &mut self,
        parameters: serde_json::Value,
    ) -> Result<serde_json::Value, LanguageServerSessionError> {
        let parameters: InitializeParams = parameters_of(parameters)
            .map_err(LanguageServerSessionError::InvalidInitializeParameters)?;
        let result = serde_json::to_value(InitializeResult {
            capabilities: server_capabilities(),
            server_info: Some(ServerInfo {
                name: SERVER_NAME.to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
        })
        .map_err(LanguageServerSessionError::MessageSerialization)?;
        self.workspace_roots = workspace_roots(&parameters, self.path_convention);
        self.workspace_edit_form = workspace_edit_form(&parameters);
        self.analysis_notes_delivery = analysis_notes_delivery(&parameters);
        self.diagnostic_data_delivery = diagnostic_data_delivery(&parameters);
        self.related_information_delivery = related_information_delivery(&parameters);
        self.diagnostic_tags_the_client_shows = diagnostic_tags_the_client_shows(&parameters);
        self.hover_text_format = hover_text_format(&parameters);
        self.code_action_literal_support = code_action_literal_support(&parameters);
        self.phase = ServerPhase::Running;
        if client_registers_watched_files_dynamically(&parameters) {
            self.register_watched_files(watched_file_pattern_form(&parameters))?;
        }
        Ok(result)
    }

    pub fn workspace_roots(&self) -> &[PathBuf] {
        &self.workspace_roots
    }

    pub fn take_outgoing_messages(&mut self) -> Vec<JsonRpcMessage> {
        std::mem::take(&mut self.outgoing_messages)
    }

    /// Hands out the snapshots that the host analyses now. At most four analyses run at once. Of
    /// the snapshots beyond that limit the newest waits, and a later call hands it out after an
    /// analysis ended.
    ///
    /// An analysis runs until the host passes its result to [`Self::complete_analysis`] or its
    /// snapshot to [`Self::discard_snapshot`].
    pub fn take_analyses_to_start(&mut self) -> Vec<AnalysisSnapshot> {
        let free_places = MOST_ANALYSES_RUNNING_AT_ONCE.saturating_sub(self.running_analyses);
        let mut started = std::mem::take(&mut self.analyses_to_start);
        let beyond_the_limit = started.split_off(free_places.min(started.len()));
        self.analyses_to_start
            .extend(beyond_the_limit.into_iter().last());
        self.running_analyses += started.len();
        started
    }

    /// Takes back a snapshot that the host will not analyse.
    pub fn discard_snapshot(&mut self, snapshot: AnalysisSnapshot) {
        drop(snapshot);
        self.one_analysis_ended();
    }

    fn one_analysis_ended(&mut self) {
        self.running_analyses = self.running_analyses.saturating_sub(1);
    }

    pub fn handle_client_message(
        &mut self,
        message: JsonRpcMessage,
    ) -> Result<ClientMessageOutcome, LanguageServerSessionError> {
        match message {
            JsonRpcMessage::Notification(notification) if notification.method == Exit::METHOD => {
                return Ok(ClientMessageOutcome::Exit(match self.phase {
                    ServerPhase::ShutdownRequested => ServerExit::ExitAfterShutdownRequest,
                    ServerPhase::AwaitingInitialize | ServerPhase::Running => {
                        ServerExit::ExitWithoutShutdownRequest
                    }
                }));
            }
            JsonRpcMessage::Request(request) if self.phase == ServerPhase::AwaitingInitialize => {
                self.handle_request_before_initialize(request)?;
            }
            JsonRpcMessage::Notification(_) if self.phase == ServerPhase::AwaitingInitialize => {}
            JsonRpcMessage::Request(request) => self.handle_request(request)?,
            JsonRpcMessage::Notification(notification) => {
                self.handle_notification(notification)?;
            }
            JsonRpcMessage::Response(_) => {}
        }
        Ok(ClientMessageOutcome::KeepServing)
    }

    pub fn schedule_recheck_of_unchanged_documents(&mut self) {
        self.schedule_analysis();
    }

    pub fn complete_analysis(
        &mut self,
        completed: CompletedAnalysis,
    ) -> Result<(), LanguageServerSessionError> {
        self.one_analysis_ended();
        if matches!(completed.outcome, Err(CheckError::Cancelled(_)))
            || completed.generation != self.scheduled_generation
            || self.phase == ServerPhase::ShutdownRequested
        {
            return Ok(());
        }
        let analysis = match completed.outcome {
            Ok(analysis) => analysis,
            Err(error) => return self.report_check_failure(&error),
        };
        let the_client_shows_a_failed_check = self.shown_check_failure.take().is_some();
        for unplaced in &analysis.unplaced {
            self.log(MessageType::WARNING, unplaced_log_message(unplaced))?;
        }
        let mut publications: Vec<(Uri, Vec<lsp_types::Diagnostic>)> = Vec::new();
        for file in &analysis.files {
            let diagnostics = file
                .diagnostics
                .iter()
                .map(|published| self.editor_diagnostic(published))
                .collect::<Result<Vec<_>, _>>()?;
            publications.push((file.uri.clone(), diagnostics));
        }
        let shown_notes: BTreeSet<String> = match self.analysis_notes_delivery {
            AnalysisNotesDelivery::ClientIgnoresAnalysisNotes => {
                analysis.notes.iter().map(AnalysisNote::worded).collect()
            }
            AnalysisNotesDelivery::ClientReadsAnalysisNotes => BTreeSet::new(),
        };
        let withdrawn: Vec<Uri> = self
            .last_publication_of_each_file
            .iter()
            .map(|(uri, _)| uri)
            .filter(|previous| !publications.iter().any(|(uri, _)| uri == *previous))
            .cloned()
            .collect();
        for uri in withdrawn {
            self.notify(
                PublishDiagnostics::METHOD,
                PublishDiagnosticsParams {
                    uri,
                    diagnostics: Vec::new(),
                    version: None,
                },
            )?;
        }
        let mut publication_of_each_file = Vec::new();
        for (uri, diagnostics) in publications {
            let publication = FilePublication {
                version: self.version_of_open_document(&uri),
                diagnostics,
            };
            let already_sent = !the_client_shows_a_failed_check
                && self
                    .last_publication_of_each_file
                    .iter()
                    .any(|(sent_uri, sent)| *sent_uri == uri && *sent == publication);
            if !already_sent {
                self.notify(
                    PublishDiagnostics::METHOD,
                    PublishDiagnosticsParams {
                        uri: uri.clone(),
                        diagnostics: publication.diagnostics.clone(),
                        version: publication.version,
                    },
                )?;
            }
            publication_of_each_file.push((uri, publication));
        }
        self.last_publication_of_each_file = publication_of_each_file;
        let newly_shown: Vec<String> = shown_notes.difference(&self.shown_notes).cloned().collect();
        for message in newly_shown {
            self.notify(
                ShowMessage::METHOD,
                ShowMessageParams {
                    typ: MessageType::INFO,
                    message,
                },
            )?;
        }
        self.shown_notes = shown_notes;
        if self.analysis_notes_delivery == AnalysisNotesDelivery::ClientReadsAnalysisNotes
            && (the_client_shows_a_failed_check
                || self.last_sent_analysis_notes.as_ref() != Some(&analysis.notes))
        {
            self.notify(
                ANALYSIS_NOTES_METHOD,
                AnalysisNotesParams {
                    notes: &analysis.notes,
                },
            )?;
            self.last_sent_analysis_notes = Some(analysis.notes.clone());
        }
        self.published = analysis;
        Ok(())
    }

    fn version_of_open_document(&self, uri: &Uri) -> Option<i32> {
        self.open_documents
            .values()
            .find(|document| document.uri == *uri)
            .map(|document| document.version)
    }

    fn send(&mut self, message: JsonRpcMessage) {
        self.outgoing_messages.push(message);
    }

    fn notify(
        &mut self,
        method: &str,
        parameters: impl Serialize,
    ) -> Result<(), LanguageServerSessionError> {
        let params = serde_json::to_value(parameters)
            .map_err(LanguageServerSessionError::MessageSerialization)?;
        self.send(JsonRpcMessage::Notification(JsonRpcNotification {
            method: method.to_owned(),
            params,
        }));
        Ok(())
    }

    fn respond(&mut self, id: RequestId, outcome: ResponseOutcome) {
        self.send(JsonRpcMessage::Response(JsonRpcResponse { id, outcome }));
    }

    fn respond_with(
        &mut self,
        id: RequestId,
        result: impl Serialize,
    ) -> Result<(), LanguageServerSessionError> {
        let value = serde_json::to_value(result)
            .map_err(LanguageServerSessionError::MessageSerialization)?;
        self.respond(id, ResponseOutcome::Result(value));
        Ok(())
    }

    fn respond_with_error(&mut self, id: RequestId, code: JsonRpcErrorCode, message: String) {
        self.respond(
            id,
            ResponseOutcome::Error(ResponseError {
                code: code.number(),
                message,
                data: None,
            }),
        );
    }

    fn log(
        &mut self,
        kind: MessageType,
        message: String,
    ) -> Result<(), LanguageServerSessionError> {
        self.notify(LogMessage::METHOD, LogMessageParams { typ: kind, message })
    }

    fn register_watched_files(
        &mut self,
        pattern_form: WatchedFilePatternForm,
    ) -> Result<(), LanguageServerSessionError> {
        let explicit_configuration_file = match pattern_form {
            WatchedFilePatternForm::ClientMatchesRelativePatterns => self
                .configuration_file
                .as_deref()
                .and_then(|path| watcher_of_one_file(path, self.path_convention)),
            WatchedFilePatternForm::ClientMatchesTextPatternsOnly => None,
        };
        let options = DidChangeWatchedFilesRegistrationOptions {
            watchers: WATCHED_FILE_GLOBS
                .iter()
                .map(|glob| FileSystemWatcher {
                    glob_pattern: GlobPattern::String((*glob).to_owned()),
                    kind: None,
                })
                .chain(explicit_configuration_file)
                .collect(),
        };
        let registration = Registration {
            id: WATCHED_FILES_REGISTRATION_ID.to_owned(),
            method: DidChangeWatchedFiles::METHOD.to_owned(),
            register_options: Some(
                serde_json::to_value(options)
                    .map_err(LanguageServerSessionError::MessageSerialization)?,
            ),
        };
        let params = serde_json::to_value(RegistrationParams {
            registrations: vec![registration],
        })
        .map_err(LanguageServerSessionError::MessageSerialization)?;
        self.send(JsonRpcMessage::Request(JsonRpcRequest {
            id: RequestId::Text(WATCHED_FILES_REGISTRATION_ID.to_owned()),
            method: RegisterCapability::METHOD.to_owned(),
            params,
        }));
        Ok(())
    }

    fn editor_diagnostic(
        &self,
        published: &PublishedDiagnostic,
    ) -> Result<lsp_types::Diagnostic, LanguageServerSessionError> {
        let data = match self.diagnostic_data_delivery {
            DiagnosticDataDelivery::ClientDropsDiagnosticData => None,
            DiagnosticDataDelivery::ClientKeepsDiagnosticData => Some(
                serde_json::to_value(FindingData {
                    rule: &published.rule,
                    statement: &published.statement,
                    help: published.help.as_deref(),
                })
                .map_err(LanguageServerSessionError::MessageSerialization)?,
            ),
        };
        let tags: Vec<DiagnosticTag> = published
            .reported_text
            .map(editor_tag)
            .into_iter()
            .filter(|tag| self.diagnostic_tags_the_client_shows.contains(tag))
            .collect();
        let related_information = match self.related_information_delivery {
            RelatedInformationDelivery::ClientShowsRelatedInformation => {
                published.diagnostic.related_information.clone()
            }
            RelatedInformationDelivery::ClientIgnoresRelatedInformation => None,
        };
        Ok(lsp_types::Diagnostic {
            data,
            tags: (!tags.is_empty()).then_some(tags),
            related_information,
            ..published.diagnostic.clone()
        })
    }

    fn schedule_analysis(&mut self) {
        self.scheduled_generation = self.scheduled_generation.next();
        std::mem::replace(
            &mut self.scheduled_analysis_cancellation,
            AnalysisCancellationRequester::new(),
        )
        .request_cancellation();
        let paths: Vec<PathBuf> = if self.workspace_roots.is_empty() {
            self.open_documents.keys().cloned().collect()
        } else {
            self.workspace_roots.clone()
        };
        self.analyses_to_start.push(AnalysisSnapshot {
            generation: self.scheduled_generation,
            path_convention: self.path_convention,
            paths,
            open_documents: self.open_documents.clone(),
            cancellation: self.scheduled_analysis_cancellation.cancellation(),
        });
    }

    fn report_check_failure(
        &mut self,
        error: &CheckError,
    ) -> Result<(), LanguageServerSessionError> {
        self.log(MessageType::ERROR, format!("the check failed: {error}"))?;
        let message = check_failure_message(error, (self.help_for_check_error)(error));
        if self.shown_check_failure.as_deref() == Some(message.as_str()) {
            return Ok(());
        }
        self.notify(
            ShowMessage::METHOD,
            ShowMessageParams {
                typ: MessageType::ERROR,
                message: message.clone(),
            },
        )?;
        self.shown_check_failure = Some(message);
        Ok(())
    }

    fn document_path(&mut self, uri: &Uri) -> Result<Option<PathBuf>, LanguageServerSessionError> {
        match path_of_file_uri(uri, self.path_convention) {
            Ok(path) => Ok(Some(path)),
            Err(problem) => {
                self.log(
                    MessageType::INFO,
                    format!(
                        "{} is not checked because {}",
                        uri.as_str(),
                        uri_problem(&problem)
                    ),
                )?;
                Ok(None)
            }
        }
    }

    fn did_open(
        &mut self,
        parameters: DidOpenTextDocumentParams,
    ) -> Result<(), LanguageServerSessionError> {
        let document = parameters.text_document;
        let Some(path) = self.document_path(&document.uri)? else {
            return Ok(());
        };
        self.published
            .withhold_findings_that_read(&path, self.configuration_file.as_deref());
        self.published
            .verify_against_opened_text(&path, &document.text);
        self.open_documents.insert(
            path,
            OpenDocument {
                uri: document.uri,
                version: document.version,
                text: document.text,
            },
        );
        self.schedule_analysis();
        Ok(())
    }

    fn did_change(
        &mut self,
        parameters: DidChangeTextDocumentParams,
    ) -> Result<(), LanguageServerSessionError> {
        let Some(path) = self.document_path(&parameters.text_document.uri)? else {
            return Ok(());
        };
        let Some(document) = self.open_documents.get(&path) else {
            return self.log(
                MessageType::ERROR,
                format!(
                    "{} changed without being opened first",
                    parameters.text_document.uri.as_str()
                ),
            );
        };
        let mut texts = vec![document.text.clone()];
        let uri = document.uri.clone();
        for change in &parameters.content_changes {
            let latest = texts.last().map_or("", String::as_str);
            match applied_change(latest, change) {
                Ok(changed) => texts.push(changed),
                Err(ContentChangeFailure::RangeOutsideTheDocument(range)) => {
                    return self.log(
                        MessageType::ERROR,
                        format!(
                            "a change of {} names range {}:{}-{}:{}, which lies outside the document, so the server keeps the earlier text",
                            parameters.text_document.uri.as_str(),
                            range.start.line,
                            range.start.character,
                            range.end.line,
                            range.end.character
                        ),
                    );
                }
            }
        }
        self.published.follow_text_changes(&path, &texts);
        self.published
            .withhold_findings_that_read(&path, self.configuration_file.as_deref());
        self.open_documents.insert(
            path,
            OpenDocument {
                uri,
                version: parameters.text_document.version,
                text: texts.pop().unwrap_or_default(),
            },
        );
        self.schedule_analysis();
        Ok(())
    }

    fn did_close(
        &mut self,
        parameters: &DidCloseTextDocumentParams,
    ) -> Result<(), LanguageServerSessionError> {
        let Some(path) = self.document_path(&parameters.text_document.uri)? else {
            return Ok(());
        };
        self.open_documents.remove(&path);
        self.withhold_findings_after_a_change_outside_the_editor(&path);
        self.schedule_analysis();
        Ok(())
    }

    fn withhold_findings_after_a_change_outside_the_editor(&mut self, path: &Path) {
        self.published.withhold_findings_in(path);
        self.published
            .withhold_findings_that_read(path, self.configuration_file.as_deref());
    }

    fn files_changed_on_disk(&mut self, uris: &[&Uri]) {
        let paths: Vec<PathBuf> = uris
            .iter()
            .filter_map(|uri| path_of_file_uri(uri, self.path_convention).ok())
            .collect();
        if paths.is_empty() {
            return;
        }
        for path in paths {
            if !self.open_documents.contains_key(&path) {
                self.withhold_findings_after_a_change_outside_the_editor(&path);
            }
        }
        self.schedule_analysis();
    }

    fn did_change_watched_files(&mut self, parameters: &DidChangeWatchedFilesParams) {
        let uris: Vec<&Uri> = parameters
            .changes
            .iter()
            .map(|change| &change.uri)
            .collect();
        self.files_changed_on_disk(&uris);
    }

    fn did_save(&mut self, parameters: &DidSaveTextDocumentParams) {
        self.files_changed_on_disk(&[&parameters.text_document.uri]);
    }

    fn hover(&self, parameters: &HoverParams) -> Option<Hover> {
        let position = &parameters.text_document_position_params;
        let path = path_of_file_uri(&position.text_document.uri, self.path_convention).ok()?;
        let findings = self
            .published
            .files
            .iter()
            .filter(|file| file.path == path)
            .flat_map(|file| &file.diagnostics)
            .filter(|published| {
                published.validity == PublishedValidity::MatchesTheCurrentText
                    && position_is_within(position.position, published.diagnostic.range)
            })
            .map(|published| (published.diagnostic.range, finding_hover_blocks(published)));
        let targets = self
            .published
            .hover_targets
            .iter()
            .filter(|target| {
                target.path == path
                    && target.validity == PublishedValidity::MatchesTheCurrentText
                    && position_is_within(position.position, target.range)
            })
            .map(|target| (target.range, hover_target_blocks(&target.content)));
        let sections: Vec<(Range, Vec<HoverBlock>)> = findings.chain(targets).collect();
        let range = sections.first()?.0;
        let blocks: Vec<HoverBlock> = sections
            .into_iter()
            .enumerate()
            .flat_map(|(index, (_, blocks))| {
                (index > 0)
                    .then_some(HoverBlock::Separator)
                    .into_iter()
                    .chain(blocks)
            })
            .collect();
        let kind = match self.hover_text_format {
            HoverTextFormat::Markdown => MarkupKind::Markdown,
            HoverTextFormat::PlainText => MarkupKind::PlainText,
        };
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind,
                value: rendered_hover(&blocks, self.hover_text_format),
            }),
            range: Some(range),
        })
    }

    fn declarations_at(&self, position: &TextDocumentPositionParams) -> Vec<&PlacedText> {
        let Ok(path) = path_of_file_uri(&position.text_document.uri, self.path_convention) else {
            return Vec::new();
        };
        let valid_links = || {
            self.published
                .navigation_links
                .iter()
                .filter(|link| link.validity == PublishedValidity::MatchesTheCurrentText)
        };
        let mut declarations: Vec<&PlacedText> = Vec::new();
        for link in valid_links().filter(|link| {
            link.reference.path == path
                && position_is_within(position.position, link.reference.range)
        }) {
            if !declarations.contains(&&link.declaration) {
                declarations.push(&link.declaration);
            }
        }
        if declarations.is_empty() {
            for link in valid_links().filter(|link| {
                link.declaration.path == path
                    && position_is_within(position.position, link.declaration.range)
            }) {
                if !declarations.contains(&&link.declaration) {
                    declarations.push(&link.declaration);
                }
            }
        }
        declarations
    }

    fn definition(&self, parameters: &GotoDefinitionParams) -> Option<GotoDefinitionResponse> {
        let declarations = self.declarations_at(&parameters.text_document_position_params);
        (!declarations.is_empty()).then(|| {
            GotoDefinitionResponse::Array(
                declarations
                    .into_iter()
                    .map(|declaration| Location {
                        uri: declaration.uri.clone(),
                        range: declaration.range,
                    })
                    .collect(),
            )
        })
    }

    fn occurrences_of_the_symbol_at(
        &self,
        position: &TextDocumentPositionParams,
    ) -> Vec<(&PlacedText, DocumentHighlightKind)> {
        let declarations = self.declarations_at(position);
        let mut occurrences: Vec<(&PlacedText, DocumentHighlightKind)> = declarations
            .iter()
            .map(|declaration| (*declaration, DocumentHighlightKind::WRITE))
            .collect();
        for link in self.published.navigation_links.iter().filter(|link| {
            link.validity == PublishedValidity::MatchesTheCurrentText
                && declarations.contains(&&link.declaration)
        }) {
            let occurrence = (&link.reference, DocumentHighlightKind::READ);
            if !occurrences.contains(&occurrence) {
                occurrences.push(occurrence);
            }
        }
        occurrences
    }

    fn references(&self, parameters: &ReferenceParams) -> Vec<Location> {
        self.occurrences_of_the_symbol_at(&parameters.text_document_position)
            .into_iter()
            .filter(|(_, kind)| {
                parameters.context.include_declaration || *kind == DocumentHighlightKind::READ
            })
            .map(|(placed, _)| Location {
                uri: placed.uri.clone(),
                range: placed.range,
            })
            .collect()
    }

    fn document_highlights(&self, parameters: &DocumentHighlightParams) -> Vec<DocumentHighlight> {
        let Ok(path) = path_of_file_uri(
            &parameters.text_document_position_params.text_document.uri,
            self.path_convention,
        ) else {
            return Vec::new();
        };
        self.occurrences_of_the_symbol_at(&parameters.text_document_position_params)
            .into_iter()
            .filter(|(placed, _)| placed.path == path)
            .map(|(placed, kind)| DocumentHighlight {
                range: placed.range,
                kind: Some(kind),
            })
            .collect()
    }

    fn workspace_edit(&self, fix: &PublishedFix) -> WorkspaceEdit {
        match self.workspace_edit_form {
            WorkspaceEditForm::UnversionedChanges => WorkspaceEdit {
                changes: Some(
                    fix.edits
                        .iter()
                        .map(|file| (file.uri.clone(), text_edits_of(file)))
                        .collect(),
                ),
                ..WorkspaceEdit::default()
            },
            WorkspaceEditForm::VersionedDocumentChanges => WorkspaceEdit {
                document_changes: Some(DocumentChanges::Edits(
                    fix.edits
                        .iter()
                        .map(|file| TextDocumentEdit {
                            text_document: OptionalVersionedTextDocumentIdentifier {
                                uri: file.uri.clone(),
                                version: self
                                    .open_documents
                                    .get(&file.path)
                                    .map(|document| document.version),
                            },
                            edits: text_edits_of(file).into_iter().map(OneOf::Left).collect(),
                        })
                        .collect(),
                )),
                ..WorkspaceEdit::default()
            },
        }
    }

    fn code_actions(
        &self,
        parameters: &CodeActionParams,
    ) -> Result<Vec<CodeActionOrCommand>, LanguageServerSessionError> {
        let Ok(path) = path_of_file_uri(&parameters.text_document.uri, self.path_convention) else {
            return Ok(Vec::new());
        };
        let file = self.published.files.iter().find(|file| file.path == path);
        let only = parameters.context.only.as_deref();
        let mut actions = Vec::new();
        let mut offered_edits: Vec<Vec<TextEdit>> = Vec::new();
        for published in file
            .into_iter()
            .flat_map(|file| &file.diagnostics)
            .filter(|published| {
                published.validity == PublishedValidity::MatchesTheCurrentText
                    && ranges_touch(published.diagnostic.range, parameters.range)
            })
        {
            let diagnostic = self.editor_diagnostic(published)?;
            for fix in published.fixes.iter().filter(|fix| {
                fix.validity == PublishedValidity::MatchesTheCurrentText
                    && kind_is_requested(&fix.kind, only)
            }) {
                offered_edits.push(fix.edits.iter().flat_map(text_edits_of).collect());
                actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                    title: fix.title.clone(),
                    kind: Some(fix.kind.clone()),
                    diagnostics: Some(vec![diagnostic.clone()]),
                    edit: Some(self.workspace_edit(fix)),
                    command: None,
                    is_preferred: Some(fix.preferred == FixPreference::PreferredSafeFix),
                    disabled: None,
                    data: None,
                }));
            }
        }
        for rewrite in self.published.rewrites.iter().filter(|rewrite| {
            rewrite.path == path
                && rewrite.validity == PublishedValidity::MatchesTheCurrentText
                && ranges_touch(rewrite.range, parameters.range)
                && kind_is_requested(&rewrite.rewrite.kind, only)
        }) {
            let edits: Vec<TextEdit> = rewrite
                .rewrite
                .edits
                .iter()
                .flat_map(text_edits_of)
                .collect();
            if offered_edits.contains(&edits) {
                continue;
            }
            actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: rewrite.rewrite.title.clone(),
                kind: Some(rewrite.rewrite.kind.clone()),
                diagnostics: None,
                edit: Some(self.workspace_edit(&rewrite.rewrite)),
                command: None,
                is_preferred: None,
                disabled: None,
                data: None,
            }));
        }
        let fix_all_kind = CodeActionKind::new(FIX_ALL_KIND);
        let fix_all_is_requested = only.is_some() && kind_is_requested(&fix_all_kind, only);
        if fix_all_is_requested
            && self.code_action_literal_support
                == CodeActionLiteralSupport::ClientAcceptsCodeActionLiterals
            && let Some(fix_all) = file.and_then(fix_all_of)
        {
            actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: FIX_ALL_TITLE.to_owned(),
                kind: Some(fix_all_kind),
                diagnostics: None,
                edit: Some(self.workspace_edit(&fix_all)),
                command: None,
                is_preferred: None,
                disabled: None,
                data: None,
            }));
        }
        Ok(actions)
    }

    fn read_editor_projects(
        &self,
        renamed_files: &[RenamedFile],
    ) -> Result<Vec<Project>, CheckError> {
        let mut texts: BTreeMap<PathBuf, String> = self
            .open_documents
            .iter()
            .map(|(path, document)| (path.clone(), document.text.clone()))
            .collect();
        for file in renamed_files {
            texts.insert(PathBuf::from(&file.name), file.text.clone());
        }
        let paths: Vec<PathBuf> = if self.workspace_roots.is_empty() {
            self.open_documents.keys().cloned().collect()
        } else {
            self.workspace_roots.clone()
        };
        self.project_reader.read_projects(&paths, &texts)
    }

    fn project_holding(projects: Vec<Project>, path: &Path) -> Option<(Project, SourceId)> {
        projects.into_iter().find_map(|project| {
            let source = project
                .documents()
                .iter()
                .find(|document| Path::new(document.source().name()) == path)?
                .source()
                .id();
            Some((project, source))
        })
    }

    fn open_document_at(
        &self,
        position: &TextDocumentPositionParams,
    ) -> Result<Option<(PathBuf, Project, SourceId, ByteOffset)>, RenameRefusal> {
        let Ok(path) = path_of_file_uri(&position.text_document.uri, self.path_convention) else {
            return Ok(None);
        };
        if !self.open_documents.contains_key(&path) {
            return Ok(None);
        }
        let projects = self
            .read_editor_projects(&[])
            .map_err(|error| RenameRefusal::from(DiagnosticWording::stating(error.to_string())))?;
        let Some((project, source)) = Self::project_holding(projects, &path) else {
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
        &self,
        position: &TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>, RenameRefusal> {
        let Some((_, project, source, cursor)) = self.open_document_at(position)? else {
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

    fn rename(&self, parameters: &RenameParams) -> Result<Option<WorkspaceEdit>, RenameRefusal> {
        let Some((path, project, source, cursor)) =
            self.open_document_at(&parameters.text_document_position)?
        else {
            return Ok(None);
        };
        let reread = |renamed_files: &[RenamedFile]| {
            let projects = self
                .read_editor_projects(renamed_files)
                .map_err(|error| error.to_string())?;
            Self::project_holding(projects, &path)
                .map(|(project, _)| project)
                .ok_or_else(|| format!("\"{}\" is missing after the rename", path.display()))
        };
        let Some(rename) = rename_at(&project, source, cursor, &parameters.new_name, &reread)?
        else {
            return Ok(None);
        };
        let mut edits_by_file: BTreeMap<PathBuf, Vec<TextEdit>> = BTreeMap::new();
        for edit in rename.fix.edits() {
            let Some(text) = project.source(edit.location.source) else {
                continue;
            };
            let Some(range) = lsp_range(text, edit.location.span) else {
                continue;
            };
            edits_by_file
                .entry(PathBuf::from(text.name()))
                .or_default()
                .push(TextEdit {
                    range,
                    new_text: edit.replacement.clone(),
                });
        }
        let mut changes = Vec::new();
        for (file, edits) in edits_by_file {
            let (uri, version) = match self.open_documents.get(&file) {
                Some(document) => (document.uri.clone(), Some(document.version)),
                None => match file_uri_of_path(&file, self.path_convention) {
                    Some(uri) => (uri, None),
                    None => continue,
                },
            };
            changes.push((uri, version, edits));
        }
        Ok(Some(match self.workspace_edit_form {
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

    fn respond_with_rename_outcome(
        &mut self,
        id: RequestId,
        outcome: Result<impl Serialize, RenameRefusal>,
    ) -> Result<(), LanguageServerSessionError> {
        match outcome {
            Ok(result) => self.respond_with(id, result),
            Err(refusal) => {
                self.respond_with_error(id, JsonRpcErrorCode::RequestFailed, refusal.message());
                Ok(())
            }
        }
    }

    fn handle_request_before_initialize(
        &mut self,
        request: JsonRpcRequest,
    ) -> Result<(), LanguageServerSessionError> {
        if request.method != Initialize::METHOD {
            self.respond_with_error(
                request.id,
                JsonRpcErrorCode::ServerNotInitialized,
                format!("{} arrived before the initialize request", request.method),
            );
            return Ok(());
        }
        let sent_before = self.outgoing_messages.len();
        match self.initialize(request.params) {
            Ok(result) => {
                let registration = self.outgoing_messages.split_off(sent_before);
                self.respond(request.id, ResponseOutcome::Result(result));
                self.outgoing_messages.extend(registration);
                Ok(())
            }
            Err(LanguageServerSessionError::InvalidInitializeParameters(error)) => {
                self.respond_with_error(
                    request.id,
                    JsonRpcErrorCode::InvalidParams,
                    format!("the parameters are invalid: {error}"),
                );
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn handle_request(
        &mut self,
        request: JsonRpcRequest,
    ) -> Result<(), LanguageServerSessionError> {
        if self.phase == ServerPhase::ShutdownRequested {
            self.respond_with_error(
                request.id,
                JsonRpcErrorCode::InvalidRequest,
                format!("{} arrived after the shutdown request", request.method),
            );
            return Ok(());
        }
        let invalid = |error: serde_json::Error| format!("the parameters are invalid: {error}");
        match request.method.as_str() {
            Shutdown::METHOD => {
                self.phase = ServerPhase::ShutdownRequested;
                self.scheduled_analysis_cancellation.request_cancellation();
                self.respond(request.id, ResponseOutcome::Result(serde_json::Value::Null));
                Ok(())
            }
            HoverRequest::METHOD => match parameters_of::<HoverParams>(request.params) {
                Ok(parameters) => {
                    let hover = self.hover(&parameters);
                    self.respond_with(request.id, hover)
                }
                Err(error) => {
                    self.respond_with_error(
                        request.id,
                        JsonRpcErrorCode::InvalidParams,
                        invalid(error),
                    );
                    Ok(())
                }
            },
            PrepareRenameRequest::METHOD => {
                match parameters_of::<TextDocumentPositionParams>(request.params) {
                    Ok(parameters) => {
                        let outcome = self.prepare_rename(&parameters);
                        self.respond_with_rename_outcome(request.id, outcome)
                    }
                    Err(error) => {
                        self.respond_with_error(
                            request.id,
                            JsonRpcErrorCode::InvalidParams,
                            invalid(error),
                        );
                        Ok(())
                    }
                }
            }
            Rename::METHOD => match parameters_of::<RenameParams>(request.params) {
                Ok(parameters) => {
                    let outcome = self.rename(&parameters);
                    self.respond_with_rename_outcome(request.id, outcome)
                }
                Err(error) => {
                    self.respond_with_error(
                        request.id,
                        JsonRpcErrorCode::InvalidParams,
                        invalid(error),
                    );
                    Ok(())
                }
            },
            GotoDefinition::METHOD => match parameters_of::<GotoDefinitionParams>(request.params) {
                Ok(parameters) => {
                    let definition = self.definition(&parameters);
                    self.respond_with(request.id, definition)
                }
                Err(error) => {
                    self.respond_with_error(
                        request.id,
                        JsonRpcErrorCode::InvalidParams,
                        invalid(error),
                    );
                    Ok(())
                }
            },
            References::METHOD => match parameters_of::<ReferenceParams>(request.params) {
                Ok(parameters) => {
                    let references = self.references(&parameters);
                    self.respond_with(request.id, references)
                }
                Err(error) => {
                    self.respond_with_error(
                        request.id,
                        JsonRpcErrorCode::InvalidParams,
                        invalid(error),
                    );
                    Ok(())
                }
            },
            DocumentHighlightRequest::METHOD => {
                match parameters_of::<DocumentHighlightParams>(request.params) {
                    Ok(parameters) => {
                        let highlights = self.document_highlights(&parameters);
                        self.respond_with(request.id, highlights)
                    }
                    Err(error) => {
                        self.respond_with_error(
                            request.id,
                            JsonRpcErrorCode::InvalidParams,
                            invalid(error),
                        );
                        Ok(())
                    }
                }
            }
            CodeActionRequest::METHOD => match parameters_of::<CodeActionParams>(request.params) {
                Ok(parameters) => {
                    let actions = self.code_actions(&parameters)?;
                    self.respond_with(request.id, actions)
                }
                Err(error) => {
                    self.respond_with_error(
                        request.id,
                        JsonRpcErrorCode::InvalidParams,
                        invalid(error),
                    );
                    Ok(())
                }
            },
            _ => {
                self.respond_with_error(
                    request.id,
                    JsonRpcErrorCode::MethodNotFound,
                    format!("the server does not handle {}", request.method),
                );
                Ok(())
            }
        }
    }

    fn handle_notification(
        &mut self,
        notification: JsonRpcNotification,
    ) -> Result<(), LanguageServerSessionError> {
        let method = notification.method.clone();
        let outcome = match method.as_str() {
            DidOpenTextDocument::METHOD => {
                parameters_of(notification.params).map(|parameters| self.did_open(parameters))
            }
            DidChangeTextDocument::METHOD => {
                parameters_of(notification.params).map(|parameters| self.did_change(parameters))
            }
            DidCloseTextDocument::METHOD => {
                parameters_of(notification.params).map(|parameters| self.did_close(&parameters))
            }
            DidSaveTextDocument::METHOD => {
                parameters_of::<DidSaveTextDocumentParams>(notification.params).map(|parameters| {
                    self.did_save(&parameters);
                    Ok(())
                })
            }
            DidChangeWatchedFiles::METHOD => parameters_of::<DidChangeWatchedFilesParams>(
                notification.params,
            )
            .map(|parameters| {
                self.did_change_watched_files(&parameters);
                Ok(())
            }),
            _ => Ok(Ok(())),
        };
        match outcome {
            Ok(result) => result,
            Err(error) => self.log(
                MessageType::ERROR,
                format!("the parameters of {method} are invalid: {error}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use crate::protocol::published::PublishedFile;
    use crate::protocol::published::TrackedTextEdit;
    use actionlint_semantic::cancellation::AnalysisCancelled;
    use serde_json::json;

    fn initialized_session() -> LanguageServerSession {
        let mut session = LanguageServerSession::new(None, PathConvention::Posix);
        session.initialize(json!({ "capabilities": {} })).unwrap();
        session
    }

    fn request(id: i32, method: &str, params: serde_json::Value) -> JsonRpcMessage {
        JsonRpcMessage::Request(JsonRpcRequest {
            id: RequestId::Number(id),
            method: method.to_owned(),
            params,
        })
    }

    fn notification(method: &str, params: serde_json::Value) -> JsonRpcMessage {
        JsonRpcMessage::Notification(JsonRpcNotification {
            method: method.to_owned(),
            params,
        })
    }

    fn opened_in_version(version: i32) -> JsonRpcMessage {
        notification(
            DidOpenTextDocument::METHOD,
            json!({ "textDocument": {
                "uri": "file:///repository/a.yml",
                "languageId": "yaml",
                "version": version,
                "text": "on: push\n"
            } }),
        )
    }

    fn opened(uri: &str, text: &str) -> JsonRpcMessage {
        notification(
            DidOpenTextDocument::METHOD,
            json!({ "textDocument": { "uri": uri, "languageId": "yaml", "version": 1, "text": text } }),
        )
    }

    fn handle(session: &mut LanguageServerSession, message: JsonRpcMessage) {
        similar_asserts::assert_eq!(
            actual: session.handle_client_message(message).unwrap(),
            expected: ClientMessageOutcome::KeepServing
        );
    }

    fn sent_texts(session: &mut LanguageServerSession) -> Vec<String> {
        session
            .take_outgoing_messages()
            .into_iter()
            .map(|message| match message {
                JsonRpcMessage::Notification(notification) => {
                    format!("{} {}", notification.method, notification.params["message"])
                }
                JsonRpcMessage::Request(request) => request.method,
                JsonRpcMessage::Response(response) => format!("response {}", response.id),
            })
            .collect()
    }

    #[test]
    fn a_newer_generation_and_the_shutdown_request_cancel_the_scheduled_analysis() {
        let mut session = initialized_session();
        session.schedule_recheck_of_unchanged_documents();
        session.schedule_recheck_of_unchanged_documents();
        let mut started = session.take_analyses_to_start().into_iter();
        let superseded = started.next().unwrap();
        let newest = started.next().unwrap();
        assert!(superseded.cancellation.is_requested());
        assert!(!newest.cancellation.is_requested());
        handle(
            &mut session,
            request(1, Shutdown::METHOD, serde_json::Value::Null),
        );
        assert!(newest.cancellation.is_requested());
    }

    #[test]
    fn a_cancelled_analysis_of_the_scheduled_generation_publishes_nothing() {
        let mut session = initialized_session();
        session
            .complete_analysis(CompletedAnalysis {
                generation: AnalysisGeneration::default(),
                outcome: Err(CheckError::Cancelled(AnalysisCancelled)),
            })
            .unwrap();
        assert!(session.take_outgoing_messages().is_empty());
    }

    #[test]
    fn a_change_beyond_the_running_limit_starts_when_a_running_analysis_completes() {
        let mut session = initialized_session();
        let mut started: Vec<AnalysisSnapshot> = Vec::new();
        for version in 0..6 {
            handle(&mut session, opened_in_version(version));
            started.extend(session.take_analyses_to_start());
        }
        similar_asserts::assert_eq!(actual: started.len(), expected: MOST_ANALYSES_RUNNING_AT_ONCE);
        let completed = || CompletedAnalysis {
            generation: AnalysisGeneration(1),
            outcome: Err(CheckError::Cancelled(AnalysisCancelled)),
        };
        session.complete_analysis(completed()).unwrap();
        started.extend(session.take_analyses_to_start());
        let newest = started.pop().unwrap();
        similar_asserts::assert_eq!(actual: newest.generation, expected: AnalysisGeneration(6));
        assert!(!newest.cancellation.is_requested());
        similar_asserts::assert_eq!(actual: started.len(), expected: MOST_ANALYSES_RUNNING_AT_ONCE);
        session.complete_analysis(completed()).unwrap();
        started.extend(session.take_analyses_to_start());
        similar_asserts::assert_eq!(actual: started.len(), expected: MOST_ANALYSES_RUNNING_AT_ONCE);
        handle(&mut session, opened_in_version(7));
        started.extend(session.take_analyses_to_start());
        similar_asserts::assert_eq!(
            actual: started.len(),
            expected: MOST_ANALYSES_RUNNING_AT_ONCE + 1
        );
    }

    #[test]
    fn a_discarded_snapshot_frees_its_place_for_the_waiting_one() {
        let mut session = initialized_session();
        for version in 0..=MOST_ANALYSES_RUNNING_AT_ONCE {
            handle(
                &mut session,
                opened_in_version(i32::try_from(version).unwrap()),
            );
        }
        let superseded = session.take_analyses_to_start().remove(0);
        assert!(session.take_analyses_to_start().is_empty());
        session.discard_snapshot(superseded);
        let generations: Vec<AnalysisGeneration> = session
            .take_analyses_to_start()
            .iter()
            .map(|snapshot| snapshot.generation)
            .collect();
        similar_asserts::assert_eq!(actual: generations, expected: [AnalysisGeneration(5)]);
    }

    fn offered_fix_titles(session: &mut LanguageServerSession) -> Vec<serde_json::Value> {
        handle(
            session,
            request(
                7,
                CodeActionRequest::METHOD,
                json!({
                    "textDocument": { "uri": "file:///repository/a.yml" },
                    "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 9, "character": 0 } },
                    "context": { "diagnostics": [] }
                }),
            ),
        );
        let Some(JsonRpcMessage::Response(JsonRpcResponse {
            outcome: ResponseOutcome::Result(serde_json::Value::Array(actions)),
            ..
        })) = session.take_outgoing_messages().pop()
        else {
            panic!("the server answers a code action request with a list");
        };
        actions
            .into_iter()
            .map(|action| action["title"].clone())
            .collect()
    }

    fn tracked_edit(path: &str, line: u32, replaced_text: &str) -> FileEdits {
        let range = Range {
            start: Position { line, character: 0 },
            end: Position {
                line,
                character: u32::try_from(replaced_text.len()).unwrap(),
            },
        };
        FileEdits {
            path: PathBuf::from(path),
            uri: Uri::from_str(&format!("file://{path}")).unwrap(),
            edits: vec![TrackedTextEdit {
                edit: TextEdit {
                    range,
                    new_text: "renamed".to_owned(),
                },
                replaced_text: replaced_text.to_owned(),
            }],
        }
    }

    fn published_diagnostic_with_fixes(fixes: Vec<PublishedFix>) -> PublishedDiagnostic {
        PublishedDiagnostic {
            rule: "rule".to_owned(),
            code: "code".to_owned(),
            statement: "rename".to_owned(),
            help: None,
            reported_text: None,
            github_verdict: crate::protocol::published::FindingGithubVerdict {
                evaluation_point: None,
                blocking: actionlint_diagnostics::Blocking::BlocksTheCheck,
            },
            diagnostic: lsp_types::Diagnostic {
                range: tracked_edit("/repository/a.yml", 0, "name: a").edits[0]
                    .edit
                    .range,
                message: "rename".to_owned(),
                ..lsp_types::Diagnostic::default()
            },
            fixes,
            origin_text: "name: a".to_owned(),
            syntax_context: std::sync::Arc::new(
                actionlint::editor_features::syntax_context::FindingSyntaxContext::OriginIsNotAWorkflowOrActionManifest,
            ),
            depends_on: BTreeSet::new(),
            validity: PublishedValidity::MatchesTheCurrentText,
        }
    }

    fn safe_fix_replacing(
        line: u32,
        start: u32,
        end: u32,
        preferred: FixPreference,
    ) -> PublishedFix {
        let mut edits = tracked_edit("/repository/a.yml", line, "");
        edits.edits[0].edit.range = Range {
            start: Position {
                line,
                character: start,
            },
            end: Position {
                line,
                character: end,
            },
        };
        PublishedFix {
            title: format!("Replace {line}:{start}"),
            kind: CodeActionKind::QUICKFIX,
            preferred,
            edits: vec![edits],
            validity: PublishedValidity::MatchesTheCurrentText,
        }
    }

    #[test]
    fn fix_all_takes_each_safe_fix_once_and_skips_a_fix_that_overlaps_an_earlier_one() {
        let file = PublishedFile {
            path: PathBuf::from("/repository/a.yml"),
            uri: Uri::from_str("file:///repository/a.yml").unwrap(),
            diagnostics: vec![
                published_diagnostic_with_fixes(vec![
                    safe_fix_replacing(0, 0, 4, FixPreference::PreferredSafeFix),
                    safe_fix_replacing(0, 2, 6, FixPreference::PreferredSafeFix),
                    safe_fix_replacing(0, 4, 4, FixPreference::PreferredSafeFix),
                ]),
                published_diagnostic_with_fixes(vec![
                    safe_fix_replacing(0, 0, 4, FixPreference::PreferredSafeFix),
                    safe_fix_replacing(1, 0, 2, FixPreference::NeedsReview),
                    safe_fix_replacing(2, 4, 6, FixPreference::PreferredSafeFix),
                    safe_fix_replacing(2, 6, 8, FixPreference::PreferredSafeFix),
                ]),
            ],
        };
        let ranges: Vec<(u32, u32, u32)> = fix_all_of(&file)
            .into_iter()
            .flat_map(|fix| fix.edits)
            .flat_map(|edits| edits.edits)
            .map(|tracked| {
                (
                    tracked.edit.range.start.line,
                    tracked.edit.range.start.character,
                    tracked.edit.range.end.character,
                )
            })
            .collect();
        similar_asserts::assert_eq!(actual: ranges, expected: [(0, 0, 4), (2, 4, 6), (2, 6, 8)]);
    }

    #[test]
    fn an_edit_of_a_second_file_a_fix_modifies_withholds_that_fix() {
        let mut session = initialized_session();
        for (uri, text) in [
            ("file:///repository/a.yml", "name: a\n"),
            ("file:///repository/b.yml", "name: b\n"),
            ("file:///repository/c.yml", "name: c\n"),
        ] {
            handle(&mut session, opened(uri, text));
        }
        session.published = PublishedAnalysis {
            files: vec![PublishedFile {
                path: PathBuf::from("/repository/a.yml"),
                uri: Uri::from_str("file:///repository/a.yml").unwrap(),
                diagnostics: vec![published_diagnostic_with_fixes(vec![PublishedFix {
                    title: "Rename both".to_owned(),
                    kind: CodeActionKind::QUICKFIX,
                    preferred: FixPreference::PreferredSafeFix,
                    edits: vec![
                        tracked_edit("/repository/a.yml", 0, "name: a"),
                        tracked_edit("/repository/b.yml", 0, "name: b"),
                    ],
                    validity: PublishedValidity::MatchesTheCurrentText,
                }])],
            }],
            hover_targets: Vec::new(),
            rewrites: Vec::new(),
            navigation_links: Vec::new(),
            unplaced: Vec::new(),
            notes: Vec::new(),
        };
        let rename_both = vec![json!("Rename both")];
        let changed = |uri: &str| {
            notification(
                DidChangeTextDocument::METHOD,
                json!({
                    "textDocument": { "uri": uri, "version": 2 },
                    "contentChanges": [{ "text": "name: changed\n" }]
                }),
            )
        };
        let changed_on_disk = |uri: &str| {
            notification(
                DidChangeWatchedFiles::METHOD,
                json!({ "changes": [{ "uri": uri, "type": 2 }] }),
            )
        };
        handle(&mut session, changed("file:///repository/c.yml"));
        handle(&mut session, changed_on_disk("file:///repository/b.yml"));
        similar_asserts::assert_eq!(
            actual: offered_fix_titles(&mut session),
            expected: rename_both
        );
        handle(&mut session, changed("file:///repository/b.yml"));
        similar_asserts::assert_eq!(
            actual: offered_fix_titles(&mut session),
            expected: Vec::<serde_json::Value>::new()
        );
    }

    #[test]
    fn a_failed_check_shows_its_message_with_help_once_until_a_check_succeeds() {
        const HELP_OF_THE_HOST: &str = "set network.cache-directory";
        let mut session = initialized_session().with_help_for_check_errors(|error| {
            matches!(error, CheckError::NoCacheDirectory).then_some(HELP_OF_THE_HOST)
        });
        let mut complete = |outcome| {
            session
                .complete_analysis(CompletedAnalysis {
                    generation: AnalysisGeneration::default(),
                    outcome,
                })
                .unwrap();
        };
        complete(Err(CheckError::NoCacheDirectory));
        complete(Err(CheckError::NoCacheDirectory));
        complete(Ok(PublishedAnalysis::default()));
        complete(Err(CheckError::NoCacheDirectory));
        let log = format!(
            "window/logMessage {}",
            json!(format!(
                "the check failed: {}",
                CheckError::NoCacheDirectory
            ))
        );
        let shown = format!(
            "window/showMessage {}",
            json!(formatdoc! {r#"
                the check failed: {}

                help: {HELP_OF_THE_HOST}"#,
                CheckError::NoCacheDirectory,
            })
        );
        similar_asserts::assert_eq!(
            actual: sent_texts(&mut session),
            expected: [&log, &shown, &log, &log, &shown].map(String::clone)
        );
    }

    #[test]
    fn analyses_that_complete_after_the_shutdown_request_are_dropped() {
        let mut session = initialized_session();
        handle(
            &mut session,
            request(1, Shutdown::METHOD, serde_json::Value::Null),
        );
        let published = PublishedAnalysis {
            files: vec![PublishedFile {
                path: PathBuf::from("/repository/.github/workflows/ci.yml"),
                uri: Uri::from_str("file:///repository/.github/workflows/ci.yml").unwrap(),
                diagnostics: Vec::new(),
            }],
            hover_targets: Vec::new(),
            rewrites: Vec::new(),
            navigation_links: Vec::new(),
            unplaced: Vec::new(),
            notes: Vec::new(),
        };
        session
            .complete_analysis(CompletedAnalysis {
                generation: AnalysisGeneration::default(),
                outcome: Ok(published),
            })
            .unwrap();
        session
            .complete_analysis(CompletedAnalysis {
                generation: AnalysisGeneration::default(),
                outcome: Err(CheckError::NoCacheDirectory),
            })
            .unwrap();
        similar_asserts::assert_eq!(actual: sent_texts(&mut session), expected: ["response 1"]);
    }

    #[test]
    fn before_the_initialize_request_requests_are_refused_and_notifications_dropped() {
        let mut session = LanguageServerSession::new(None, PathConvention::Posix);
        handle(
            &mut session,
            opened("file:///repository/a.yml", "on: push\n"),
        );
        handle(&mut session, request(1, HoverRequest::METHOD, json!({})));
        handle(
            &mut session,
            request(2, Initialize::METHOD, json!({ "capabilities": 3 })),
        );
        assert!(session.take_analyses_to_start().is_empty());
        let errors: Vec<(String, i32)> = session
            .take_outgoing_messages()
            .into_iter()
            .map(|message| {
                let JsonRpcMessage::Response(JsonRpcResponse {
                    id,
                    outcome: ResponseOutcome::Error(error),
                }) = message
                else {
                    panic!("the server answers with an error, not {message:?}");
                };
                (id.to_string(), error.code)
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: errors,
            expected: [
                (
                    "1".to_owned(),
                    JsonRpcErrorCode::ServerNotInitialized.number()
                ),
                ("2".to_owned(), JsonRpcErrorCode::InvalidParams.number()),
            ]
        );
        similar_asserts::assert_eq!(
            actual: session
                .handle_client_message(notification(Exit::METHOD, serde_json::Value::Null))
                .unwrap(),
            expected: ClientMessageOutcome::Exit(ServerExit::ExitWithoutShutdownRequest)
        );
    }

    #[test]
    fn the_initialize_response_precedes_the_watched_file_registration() {
        let mut session = LanguageServerSession::new(None, PathConvention::Posix);
        handle(&mut session, request(1, HoverRequest::METHOD, json!({})));
        handle(
            &mut session,
            request(
                2,
                Initialize::METHOD,
                json!({ "capabilities": { "workspace": { "didChangeWatchedFiles": { "dynamicRegistration": true } } } }),
            ),
        );
        similar_asserts::assert_eq!(
            actual: sent_texts(&mut session),
            expected: ["response 1", "response 2", RegisterCapability::METHOD]
        );
        handle(&mut session, request(3, Initialize::METHOD, json!({})));
        similar_asserts::assert_eq!(actual: sent_texts(&mut session), expected: ["response 3"]);
    }

    fn watchers_registered_by(
        configuration_file: Option<PathBuf>,
        watched_files_capability: serde_json::Value,
    ) -> Vec<serde_json::Value> {
        let mut session = LanguageServerSession::new(configuration_file, PathConvention::Posix);
        session
            .initialize(json!({
                "capabilities": { "workspace": { "didChangeWatchedFiles": watched_files_capability } }
            }))
            .unwrap();
        session
            .take_outgoing_messages()
            .into_iter()
            .filter_map(|message| match message {
                JsonRpcMessage::Request(request) => Some(request),
                JsonRpcMessage::Notification(_) | JsonRpcMessage::Response(_) => None,
            })
            .flat_map(|request| {
                similar_asserts::assert_eq!(
                    actual: (request.id.to_string(), request.method.as_str()),
                    expected: (
                        format!("{WATCHED_FILES_REGISTRATION_ID:?}"),
                        RegisterCapability::METHOD
                    )
                );
                let registration = &request.params["registrations"][0];
                similar_asserts::assert_eq!(
                    actual: (&registration["id"], &registration["method"]),
                    expected: (
                        &json!(WATCHED_FILES_REGISTRATION_ID),
                        &json!(DidChangeWatchedFiles::METHOD)
                    )
                );
                registration["registerOptions"]["watchers"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .collect()
    }

    fn watchers_of_the_globs() -> Vec<serde_json::Value> {
        WATCHED_FILE_GLOBS
            .iter()
            .map(|glob| json!({ "globPattern": glob }))
            .collect()
    }

    #[test]
    fn the_server_registers_its_globs_when_the_client_registers_watched_files_dynamically() {
        similar_asserts::assert_eq!(
            actual: watchers_registered_by(None, json!({ "dynamicRegistration": true })),
            expected: watchers_of_the_globs()
        );
        similar_asserts::assert_eq!(
            actual: watchers_registered_by(None, json!({})),
            expected: Vec::<serde_json::Value>::new()
        );
    }

    #[test]
    fn an_explicit_configuration_file_is_watched_through_a_relative_pattern_the_client_supports() {
        let configuration_file = "/settings/lint.yaml";
        let mut with_the_file = watchers_of_the_globs();
        with_the_file.push(json!({
            "globPattern": { "baseUri": "file:///settings", "pattern": "lint.yaml" }
        }));
        similar_asserts::assert_eq!(
            actual: watchers_registered_by(
                Some(PathBuf::from(configuration_file)),
                json!({ "dynamicRegistration": true, "relativePatternSupport": true })
            ),
            expected: with_the_file
        );
        similar_asserts::assert_eq!(
            actual: watchers_registered_by(
                Some(PathBuf::from(configuration_file)),
                json!({ "dynamicRegistration": true })
            ),
            expected: watchers_of_the_globs()
        );
    }

    #[test]
    fn a_save_of_the_explicit_configuration_file_withholds_the_findings_and_schedules_a_recheck() {
        let mut session = LanguageServerSession::new(
            Some(PathBuf::from("/settings/lint.yaml")),
            PathConvention::Posix,
        );
        session.initialize(json!({ "capabilities": {} })).unwrap();
        handle(
            &mut session,
            opened("file:///repository/a.yml", "name: a\n"),
        );
        session.take_analyses_to_start();
        session.published = PublishedAnalysis {
            files: vec![PublishedFile {
                path: PathBuf::from("/repository/a.yml"),
                uri: Uri::from_str("file:///repository/a.yml").unwrap(),
                diagnostics: vec![published_diagnostic_with_fixes(vec![PublishedFix {
                    title: "Rename".to_owned(),
                    kind: CodeActionKind::QUICKFIX,
                    preferred: FixPreference::PreferredSafeFix,
                    edits: vec![tracked_edit("/repository/a.yml", 0, "name: a")],
                    validity: PublishedValidity::MatchesTheCurrentText,
                }])],
            }],
            hover_targets: Vec::new(),
            rewrites: Vec::new(),
            navigation_links: Vec::new(),
            unplaced: Vec::new(),
            notes: Vec::new(),
        };
        similar_asserts::assert_eq!(
            actual: offered_fix_titles(&mut session),
            expected: vec![json!("Rename")]
        );
        handle(
            &mut session,
            notification(
                DidSaveTextDocument::METHOD,
                json!({ "textDocument": { "uri": "file:///settings/lint.yaml" } }),
            ),
        );
        similar_asserts::assert_eq!(
            actual: offered_fix_titles(&mut session),
            expected: Vec::<serde_json::Value>::new()
        );
        similar_asserts::assert_eq!(actual: session.take_analyses_to_start().len(), expected: 1);
    }

    #[test]
    fn unplaced_findings_and_unchecked_uris_are_described() {
        let unplaced = |reason| UnplacedDiagnostic {
            rule: "job-id".to_owned(),
            message: "job id is invalid".to_owned(),
            reason,
        };
        similar_asserts::assert_eq!(
            actual: unplaced_log_message(&unplaced(UnplacedLocationReason::SourceIsMissing)),
            expected: "a job-id finding has no place in the editor because its source is missing from the project: job id is invalid"
        );
        similar_asserts::assert_eq!(
            actual: unplaced_log_message(&unplaced(UnplacedLocationReason::PathHasNoFileUri(
                PathBuf::from("/a")
            ))),
            expected: "a job-id finding has no place in the editor because /a has no file URI: job id is invalid"
        );
        similar_asserts::assert_eq!(
            actual: unplaced_log_message(&unplaced(
                UnplacedLocationReason::SpanIsNotOnCharacterBoundaries
            )),
            expected: "a job-id finding has no place in the editor because its span does not start and end on character boundaries: job id is invalid"
        );
        similar_asserts::assert_eq!(
            actual: [
                FileUriProblem::NotAFileUri,
                FileUriProblem::NamesAnotherHost,
                FileUriProblem::InvalidPercentEncoding,
                FileUriProblem::PathIsNotUtf8,
                FileUriProblem::PathIsNotAbsolute,
            ]
            .map(|problem| uri_problem(&problem)),
            expected: [
                "it is not a file URI",
                "it names a host other than this machine",
                "it holds an invalid percent encoding",
                "its path is not UTF-8",
                "its path is not absolute",
            ]
        );
    }
}
